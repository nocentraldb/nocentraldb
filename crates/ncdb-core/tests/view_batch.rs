//! Many receives in one commit (NOC-755): the receives and relay
//! positions between [`View::begin_batch`] and [`View::end_batch`] reach
//! the database together, each receive still rolls back alone when it
//! fails, and a view that ends inside a batch keeps none of it, as a crash
//! would.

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
use ncdb_core::log::{Appended, State};
use ncdb_core::membership::Role;
use ncdb_core::view::View;

use space::Space;
use view_support::*;

/// The space's creator, who writes the tasks.
const A: u8 = 1;
/// The member whose view this is: a writer, with the space key.
const B: u8 = 2;

fn checks(space: &Space) -> SealChecks {
    SealChecks::new(space.space, space::key(B))
}

/// The control changes that make B a writer, then two tasks of A's.
fn changes(space: &mut Space) -> Vec<Change> {
    let genesis = space.genesis.clone();
    let add = space.add(A, B, Role::Writer, &[&genesis]);
    let envelope = space.envelope(A, B, &[&add]);
    let first = space.sealed(A, vec![field_op::create(ObjectId([1; 16]), TASK)]);
    let second = space.sealed(A, vec![field_op::create(ObjectId([2; 16]), TASK)]);
    vec![genesis, add, envelope, first, second]
}

/// Receives `changes` into `view` and gives each its relay position.
fn receive(view: &mut View, space: &Space, changes: &[Change]) {
    let mut checks = checks(space);
    for (at, change) in changes.iter().enumerate() {
        let appended = view.receive(change.bytes(), &mut checks).unwrap();
        assert!(matches!(appended, Appended::New(_)));
        view.confirm(space.space, change.id(), at as u64 + 1)
            .unwrap();
    }
}

fn folded() -> State {
    State::Folded { parked: Vec::new() }
}

#[test]
fn receives_in_a_batch_are_kept_once_it_ends() {
    let db = TempDb::new("batch-kept");
    let mut space = Space::new(A);
    let changes = changes(&mut space);
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        assert!(view.begin_batch().unwrap());
        receive(&mut view, &space, &changes);
        // Inside the batch, the view reads its own receives.
        assert_eq!(view.state(space.space, changes[4].id()), Some(folded()));
        view.end_batch().unwrap();
    }

    let view = View::open(&db.0, &lock()).unwrap();
    for (at, change) in changes.iter().enumerate() {
        assert_eq!(view.state(space.space, change.id()), Some(folded()));
        assert_eq!(
            view.relay_position(space.space, change.id()),
            Some(at as u64 + 1)
        );
    }
}

#[test]
fn a_view_that_ends_inside_a_batch_keeps_none_of_it() {
    let db = TempDb::new("batch-dropped");
    let mut space = Space::new(A);
    let changes = changes(&mut space);
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        receive(&mut view, &space, &changes[..3]);
        assert!(view.begin_batch().unwrap());
        receive(&mut view, &space, &changes[3..]);
    }

    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.state(space.space, changes[2].id()), Some(folded()));
    assert_eq!(view.state(space.space, changes[3].id()), None);
    assert_eq!(view.state(space.space, changes[4].id()), None);
}

#[test]
fn a_batch_inside_a_batch_opens_nothing_and_the_outer_one_commits() {
    let db = TempDb::new("batch-nested");
    let mut space = Space::new(A);
    let changes = changes(&mut space);
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        assert!(view.begin_batch().unwrap());
        assert!(!view.begin_batch().unwrap());
        receive(&mut view, &space, &changes);
        view.end_batch().unwrap();
        // Ending again, outside any batch, does nothing.
        view.end_batch().unwrap();
    }

    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.state(space.space, changes[4].id()), Some(folded()));
}

#[test]
fn a_receive_that_fails_inside_a_batch_rolls_back_alone() {
    let db = TempDb::new("batch-failed");
    let mut space = Space::new(A);
    let changes = changes(&mut space);
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        assert!(view.begin_batch().unwrap());
        receive(&mut view, &space, &changes[..4]);
        // A frame that does not decode fails, and the batch goes on.
        let mut checks = checks(&space);
        assert!(view.receive(&[0xff, 0x00], &mut checks).is_err());
        receive(&mut view, &space, &changes[4..]);
        view.end_batch().unwrap();
    }

    let view = View::open(&db.0, &lock()).unwrap();
    for change in &changes {
        assert_eq!(view.state(space.space, change.id()), Some(folded()));
    }
}

#[test]
fn a_batch_rolled_back_keeps_none_of_it_and_the_view_reads_the_log_again() {
    let db = TempDb::new("batch-rolled-back");
    let mut space = Space::new(A);
    let changes = changes(&mut space);
    let mut view = View::open(&db.0, &lock()).unwrap();
    receive(&mut view, &space, &changes[..3]);
    assert!(view.begin_batch().unwrap());
    receive(&mut view, &space, &changes[3..]);

    view.roll_back_batch().unwrap();

    // The view in memory and on disk holds what it held before the batch.
    assert_eq!(view.state(space.space, changes[2].id()), Some(folded()));
    assert_eq!(view.state(space.space, changes[3].id()), None);
    assert_eq!(view.relay_position(space.space, changes[4].id()), None);
    drop(view);
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.state(space.space, changes[3].id()), None);
    // Rolling back outside any batch changes nothing that was stored.
    let mut view = view;
    view.roll_back_batch().unwrap();
    assert_eq!(view.state(space.space, changes[2].id()), Some(folded()));
}
