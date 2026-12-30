//! A view brings its logs up to what another connection to its file
//! committed (NOC-1080), without decoding again the changes it holds: new
//! changes, a rejected change that another connection folded later, the
//! relay's confirmations and refusals, and positions another connection
//! forgot all read as a view that opens the file now reads them.

mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::change::Change;
use ncdb_core::checks::SealChecks;
use ncdb_core::field_op;
use ncdb_core::ids::ObjectId;
use ncdb_core::log::State;
use ncdb_core::membership::Role;
use ncdb_core::view::View;

use space::Space;
use view_support::*;

/// The space's creator, who writes the tasks.
const A: u8 = 1;
/// The member whose views these are: a writer, with the space key.
const B: u8 = 2;

fn checks(space: &Space) -> SealChecks {
    SealChecks::new(space.space, space::key(B))
}

fn receive(view: &mut View, space: &Space, changes: &[&Change]) {
    let mut checks = checks(space);
    for change in changes {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
}

/// Asserts that `view`'s log of `space` reads as that of a view that
/// opens the file now.
fn as_a_fresh_view(view: &View, db: &TempDb, space: &Space) {
    let fresh = View::open(&db.0, &lock()).unwrap();
    let (log, expected) = (
        view.log(space.space).expect("the log"),
        fresh.log(space.space).expect("the log"),
    );
    let ids: Vec<_> = expected.ids().collect();
    assert_eq!(log.ids().collect::<Vec<_>>(), ids);
    for id in &ids {
        assert_eq!(log.state(*id), expected.state(*id));
        assert_eq!(log.relay_refusal(*id), expected.relay_refusal(*id));
        assert_eq!(log.position_of(*id), expected.position_of(*id));
    }
    assert_eq!(log.state_counts(), expected.state_counts());
    assert_eq!(log.unanswered(), expected.unanswered());
    assert_eq!(log.equivocations(), expected.equivocations());
    assert_eq!(log.control_heads(), expected.control_heads());
    assert_eq!(
        log.oldest_unconfirmed_written(),
        expected.oldest_unconfirmed_written()
    );
}

#[test]
fn a_view_reads_what_another_connection_committed_as_a_fresh_view_does() {
    let db = TempDb::new("changes-elsewhere");
    let mut space = Space::new(A);
    let genesis = space.genesis.clone();
    let add = space.add(A, B, Role::Writer, &[&genesis]);
    let envelope = space.envelope(A, B, &[&add]);
    let first = space.sealed(A, vec![field_op::create(ObjectId([1; 16]), TASK)]);
    let second = space.sealed(A, vec![field_op::create(ObjectId([2; 16]), TASK)]);
    let mut other = View::open(&db.0, &lock()).unwrap();
    let mut view = View::open(&db.0, &lock()).unwrap();

    // New changes, one of them not folded: B holds no key for it yet.
    receive(&mut other, &space, &[&genesis, &first]);
    assert!(view.read_changes_from_elsewhere().unwrap());
    assert!(
        matches!(
            view.state(space.space, first.id()),
            Some(State::Rejected(_))
        ),
        "{:?}",
        view.state(space.space, first.id())
    );
    as_a_fresh_view(&view, &db, &space);

    // The key's envelope folds it, as the changes rejected are checked
    // again.
    receive(&mut other, &space, &[&add, &envelope, &second]);
    assert!(view.read_changes_from_elsewhere().unwrap());
    assert_eq!(
        view.state(space.space, first.id()),
        Some(State::Folded { parked: Vec::new() })
    );
    as_a_fresh_view(&view, &db, &space);

    // The relay's answers.
    other.confirm(space.space, genesis.id(), 1).unwrap();
    other.confirm(space.space, add.id(), 2).unwrap();
    other
        .refuse(space.space, first.id(), "invalid_change")
        .unwrap();
    assert!(view.read_changes_from_elsewhere().unwrap());
    as_a_fresh_view(&view, &db, &space);
    other.clear_refusal(space.space, first.id()).unwrap();
    other
        .refuse(space.space, second.id(), "invalid_change")
        .unwrap();
    assert!(view.read_changes_from_elsewhere().unwrap());
    as_a_fresh_view(&view, &db, &space);

    // Positions forgotten, as on a new epoch.
    other.forget_relay_positions().unwrap();
    assert!(view.read_changes_from_elsewhere().unwrap());
    as_a_fresh_view(&view, &db, &space);

    // Nothing new: only the data version is read.
    let reloads = view.reloads();
    assert!(!view.read_changes_from_elsewhere().unwrap());
    assert_eq!(view.reloads(), reloads);
}

/// A change gone from the table and another added leave the count of
/// changes as it was: the view sees that its log is no longer a prefix of
/// the table and loads it whole (NOC-1080).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_log_that_is_no_longer_a_prefix_of_the_table_is_loaded_whole() {
    let db = TempDb::new("changes-elsewhere-prefix");
    let mut space = Space::new(A);
    let genesis = space.genesis.clone();
    let add = space.add(A, B, Role::Writer, &[&genesis]);
    let envelope = space.envelope(A, B, &[&add]);
    let first = space.sealed(A, vec![field_op::create(ObjectId([1; 16]), TASK)]);
    let second = space.sealed(A, vec![field_op::create(ObjectId([2; 16]), TASK)]);
    let mut other = View::open(&db.0, &lock()).unwrap();
    let mut view = View::open(&db.0, &lock()).unwrap();
    receive(&mut other, &space, &[&genesis, &add, &envelope, &first]);
    assert!(view.read_changes_from_elsewhere().unwrap());

    let conn = rusqlite::Connection::open(&db.0).unwrap();
    conn.execute(
        "DELETE FROM log WHERE change_id = ?1",
        [first.id().0.to_vec()],
    )
    .unwrap();
    drop(conn);
    receive(&mut other, &space, &[&second]);
    assert!(view.read_changes_from_elsewhere().unwrap());

    let log = view.log(space.space).unwrap();
    assert_eq!(log.position_of(first.id()), None, "the change gone is gone");
    assert!(log.position_of(second.id()).is_some());
    as_a_fresh_view(&view, &db, &space);
}
