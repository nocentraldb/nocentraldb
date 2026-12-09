//! The tips of a space's log in the local view (NOC-138), after the view
//! is reopened and after it folds the log again for a changed lock
//! (NOC-148): the view reads the states of the log back without opening
//! its changes, so the tips open each folded sealed change once, the first
//! time they are read, and equal a full recount from then on.

mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/tips.rs"]
mod tips;
#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::checks::SealChecks;
use ncdb_core::ids::SpaceId;
use ncdb_core::log::{RejectReason, State};
use ncdb_core::model_lock::ModelLock;
use ncdb_core::view::View;
use proptest::collection::vec;
use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

use tips::{Counting, of, pool, recount};
use view_support::{RANK, TASK, TempDb, lock};

/// [`lock`] one version before, without the tasks' rank: a database
/// written under it folds again when [`lock`] opens it.
fn older() -> ModelLock {
    let mut lock = lock();
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.remove(RANK).unwrap();
    task.indexes
        .retain(|_, index| index.fields.iter().all(|f| f.field != RANK));
    lock.model.version -= 1;
    lock
}

fn carols(space: SpaceId) -> SealChecks {
    SealChecks::new(space, space::key(tips::CAROL))
}

/// Carol's view in `db`, written under `lock`, after every change of the
/// pool but the last, closed again.
fn written(db: &TempDb, lock: &ModelLock) {
    let mut view = View::open_with(&db.0, lock, carols).unwrap();
    let mut checks = Counting::new();
    let changes = &pool().changes;
    for change in &changes[..changes.len() - 1] {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
}

/// The number of folded sealed changes the view's log of the pool holds.
fn folded_sealed(view: &View) -> usize {
    pool()
        .sealed
        .iter()
        .filter(|change| {
            matches!(
                view.state(pool().space, change.id()),
                Some(State::Folded { .. })
            )
        })
        .count()
}

/// Reads the tips of the reopened `view` twice, then receives the pool's
/// last change: the first read opens each folded sealed change once, the
/// second none, and each equals a full recount. The last change, Erin's
/// removal of Bob, un-folds Bob's change, which the view read back without
/// keeping its dependencies (NOC-820): the next read counts once more,
/// opening each folded sealed change once, and the one after it none.
fn assert_rebuilt_once(mut view: View) {
    let space = pool().space;
    let mut checks = Counting::new();
    for (change, state) in view.log(space).unwrap().controls() {
        if matches!(state, Some(State::Folded { .. })) {
            ncdb_core::receive::Checks::add_control(&mut checks, change);
        }
    }
    let folded = folded_sealed(&view);
    assert!(folded > 0);

    let first = of(view.tips(space, &checks).unwrap());
    assert_eq!(checks.take_opened(), folded);
    let second = of(view.tips(space, &checks).unwrap());
    assert_eq!(checks.take_opened(), 0);

    let expected = recount(view.log(space).unwrap(), &checks, &mut view.stored_frames());
    assert_eq!(first, expected);
    assert_eq!(second, expected);

    let last = pool().changes.last().unwrap();
    view.receive(last.bytes(), &mut checks).unwrap();
    checks.take_opened();
    let after = of(view.tips(space, &checks).unwrap());
    assert_eq!(checks.take_opened(), folded_sealed(&view));
    assert_eq!(of(view.tips(space, &checks).unwrap()), after);
    assert_eq!(checks.take_opened(), 0);
    assert_eq!(
        after,
        recount(view.log(space).unwrap(), &checks, &mut view.stored_frames())
    );
}

/// The pass after a reopen reads the changes this device verified when it
/// folded them, and does not check their signatures again (NOC-859): a
/// folded change whose stored signature no longer verifies still counts.
/// A change received from the relay is checked as before.
#[test]
fn a_reopened_view_does_not_check_a_folded_change_s_signature_again() {
    let db = TempDb::new("tips-reopen-signature");
    let space = pool().space;
    let last = pool().sealed.last().unwrap();
    let before = {
        let mut view = View::open_with(&db.0, &lock(), carols).unwrap();
        let mut checks = Counting::new();
        let changes = &pool().changes;
        for change in &changes[..changes.len() - 1] {
            view.receive(change.bytes(), &mut checks).unwrap();
        }
        assert!(matches!(
            view.state(space, last.id()),
            Some(State::Folded { .. })
        ));
        of(view.tips(space, &checks).unwrap())
    };
    let mut frame = last.bytes().to_vec();
    *frame.last_mut().unwrap() ^= 1;
    rusqlite::Connection::open(&db.0)
        .unwrap()
        .execute(
            "UPDATE log SET frame = ?1 WHERE change_id = ?2",
            rusqlite::params![frame, last.id().0],
        )
        .unwrap();

    let mut view = View::open(&db.0, &lock()).unwrap();
    let checks = reopened_checks(&view);
    assert_eq!(of(view.tips(space, &checks).unwrap()), before);

    let fresh = TempDb::new("tips-relay-signature");
    let mut view = View::open_with(&fresh.0, &lock(), carols).unwrap();
    let mut checks = Counting::new();
    let changes = &pool().changes;
    for change in changes.iter().filter(|c| c.id() != last.id()) {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    view.receive(&frame, &mut checks).unwrap();
    assert_eq!(
        view.state(space, last.id()),
        Some(State::Rejected(RejectReason::BadSignature))
    );
}

/// The tips need only each change's dependencies and clock: the pass
/// after a reopen decodes no payload whole, operations and all (NOC-855).
#[test]
fn a_reopened_view_decodes_no_payload_whole_for_its_tips() {
    let db = TempDb::new("tips-reopen-whole");
    written(&db, &lock());
    let mut view = View::open(&db.0, &lock()).unwrap();
    let checks = reopened_checks(&view);
    view.tips(pool().space, &checks).unwrap();
    assert_eq!(checks.take_opened(), folded_sealed(&view));
    assert_eq!(checks.take_whole(), 0);
}

#[test]
fn a_reopened_view_opens_each_folded_change_once_for_its_tips() {
    let db = TempDb::new("tips-reopen");
    written(&db, &lock());

    assert_rebuilt_once(View::open(&db.0, &lock()).unwrap());
}

#[test]
fn a_view_folded_again_for_a_changed_lock_opens_each_folded_change_once_for_its_tips() {
    let db = TempDb::new("tips-refold");
    written(&db, &older());

    assert_rebuilt_once(View::open_with(&db.0, &lock(), carols).unwrap());
}

/// Carol's checks for the reopened `view`, which hold every control change
/// its log folded, as the member's checks do when its database opens.
fn reopened_checks(view: &View) -> Counting {
    let mut checks = Counting::new();
    let Some(log) = view.log(pool().space) else {
        return checks;
    };
    for (change, state) in log.controls() {
        if matches!(state, Some(State::Folded { .. })) {
            ncdb_core::receive::Checks::add_control(&mut checks, change);
        }
    }
    checks
}

/// The pool's changes in `order`: the first `before` of them received by
/// Carol's view, which is then opened again and reads its tips, the rest
/// received after that. After the reopen and after every later change, the
/// tips equal a full recount. Says whether a later change un-folded a
/// sealed change the reopened view read back from its log table.
fn reopened_then_received(order: &[usize], before: usize) -> bool {
    let (space, changes) = (pool().space, &pool().changes);
    let db = TempDb::new("tips-reopen-any-order");
    let before = before.min(order.len());
    {
        let mut view = View::open_with(&db.0, &lock(), carols).unwrap();
        let mut checks = Counting::new();
        for i in &order[..before] {
            view.receive(changes[*i].bytes(), &mut checks).unwrap();
        }
    }
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut checks = reopened_checks(&view);
    let read_back: Vec<_> = pool()
        .sealed
        .iter()
        .map(|change| change.id())
        .filter(|id| matches!(view.state(space, *id), Some(State::Folded { .. })))
        .collect();
    let assert_tips = |view: &mut View, checks: &Counting| {
        let Some(tips) = view.tips(space, checks) else {
            return;
        };
        let tips = of(tips);
        let expected = recount(view.log(space).unwrap(), checks, &mut view.stored_frames());
        assert_eq!(tips, expected);
    };
    assert_tips(&mut view, &checks);
    for i in &order[before..] {
        view.receive(changes[*i].bytes(), &mut checks).unwrap();
        assert_tips(&mut view, &checks);
    }
    read_back
        .iter()
        .any(|id| !matches!(view.state(space, *id), Some(State::Folded { .. })))
}

#[test]
fn a_reopened_views_tips_equal_a_full_recount_after_every_later_change_in_any_order() {
    let changes = &pool().changes;
    let mut bytes = [0u8; 32];
    bytes[..8].copy_from_slice(&820u64.to_le_bytes());
    let config = Config {
        cases: 64,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::from_seed(RngAlgorithm::ChaCha, &bytes));
    let order = vec(0..changes.len(), 0..=2 * changes.len());
    runner
        .run(&(order, 0..=2 * changes.len()), |(order, before)| {
            reopened_then_received(&order, before);
            Ok(())
        })
        .unwrap();
}

/// Every change but the revocations before the reopen, then each
/// revocation: they un-fold sealed changes the view read back from its log
/// table, and the tips follow.
#[test]
fn a_reopened_views_tips_follow_revocations_that_un_fold_changes_it_read_back() {
    let pool = pool();
    let order: Vec<usize> = (0..pool.changes.len())
        .filter(|i| !pool.revocations.contains(&pool.changes[*i]))
        .chain((0..pool.changes.len()).filter(|i| pool.revocations.contains(&pool.changes[*i])))
        .collect();
    let before = pool.changes.len() - pool.revocations.len();

    assert!(
        reopened_then_received(&order, before),
        "a revocation un-folded a change read back"
    );
}

#[test]
fn a_view_has_no_tips_for_a_space_it_holds_no_log_of() {
    let db = TempDb::new("tips-none");
    let mut view = View::open(&db.0, &lock()).unwrap();

    assert!(view.tips(pool().space, &Counting::new()).is_none());
}
