//! Where a push starts reading (NOC-819): the view keeps, per space and in
//! memory, the local position up to which the relay confirmed or refused
//! every change of the space, and a push reads the unconfirmed changes
//! from there on. A push then reads only what changed since the last one,
//! not the space's whole log, so a write costs the same at 100,000
//! changes as at 1,000. A change that becomes unconfirmed again, because
//! its refusal is cleared or the relay's epoch changed, moves the start
//! back, and a reopened view starts at the beginning.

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
use ncdb_core::membership::Role;
use ncdb_core::view::View;

use space::Space;
use view_support::*;

/// The space's creator.
const A: u8 = 1;
/// The member whose view this is: a writer, with the space key.
const B: u8 = 2;

/// B's view after the control changes that make B a writer and three
/// tasks: the changes in local order, at local positions 1 to 6.
fn received(view: &mut View, space: &mut Space) -> Vec<Change> {
    let mut checks = SealChecks::new(space.space, space::key(B));
    let genesis = space.genesis.clone();
    let add = space.add(A, B, Role::Writer, &[&genesis]);
    let envelope = space.envelope(A, B, &[&add]);
    let first = space.sealed(B, vec![field_op::create(ObjectId([1; 16]), TASK)]);
    let second = space.sealed(B, vec![field_op::create(ObjectId([2; 16]), TASK)]);
    let third = space.sealed(B, vec![field_op::create(ObjectId([3; 16]), TASK)]);
    let changes = vec![genesis, add, envelope, first, second, third];
    for change in &changes {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    changes
}

fn confirm(view: &mut View, space: &Space, changes: &[Change]) {
    for (change, position) in changes.iter().zip(1..) {
        view.confirm(space.space, change.id(), position).unwrap();
    }
}

/// What a push reads now: the local positions of the unconfirmed changes
/// after where it starts.
fn read(view: &mut View, space: &Space) -> Vec<u64> {
    let after = view.unconfirmed_after(space.space);
    let through = view.newest_local_position().unwrap();
    view.unconfirmed_to_push(space.space, after, through, 64)
        .unwrap()
        .into_iter()
        .map(|(position, _)| position)
        .collect()
}

#[test]
fn a_push_starts_at_the_beginning_of_a_new_view() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    let mut space = Space::new(A);
    received(&mut view, &mut space);

    assert_eq!(view.unconfirmed_after(space.space), 0);
    assert_eq!(read(&mut view, &space), [1, 2, 3, 4, 5, 6]);
}

#[test]
fn a_read_moves_the_start_past_the_changes_the_relay_confirmed() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    confirm(&mut view, &space, &changes[..4]);

    assert_eq!(read(&mut view, &space), [5, 6]);
    assert_eq!(view.unconfirmed_after(space.space), 4);

    confirm(&mut view, &space, &changes);
    assert!(read(&mut view, &space).is_empty());
    assert_eq!(view.unconfirmed_after(space.space), 6);
}

#[test]
fn a_refused_change_does_not_hold_the_start_back() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    confirm(&mut view, &space, &changes[..3]);
    view.refuse(space.space, changes[3].id(), "author_not_member")
        .unwrap();

    assert_eq!(read(&mut view, &space), [5, 6]);
    assert_eq!(view.unconfirmed_after(space.space), 4);
}

#[test]
fn a_cleared_refusal_moves_the_start_back_to_its_change() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    confirm(&mut view, &space, &changes[..3]);
    confirm(&mut view, &space, &changes[4..]);
    view.refuse(space.space, changes[3].id(), "author_not_member")
        .unwrap();
    assert!(read(&mut view, &space).is_empty());

    view.clear_refusal(space.space, changes[3].id()).unwrap();

    assert_eq!(view.unconfirmed_after(space.space), 3);
    assert_eq!(read(&mut view, &space), [4]);
}

#[test]
fn a_new_epoch_moves_every_start_back_to_the_beginning() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    confirm(&mut view, &space, &changes);
    assert!(read(&mut view, &space).is_empty());

    view.forget_relay_positions().unwrap();

    assert_eq!(view.unconfirmed_after(space.space), 0);
    assert_eq!(read(&mut view, &space), [1, 2, 3, 4, 5, 6]);
}

#[test]
fn a_read_that_starts_after_unconfirmed_changes_leaves_the_start_where_it_is() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    confirm(&mut view, &space, &changes[4..]);

    // The second page of a push starts after the first page's changes,
    // which are still unconfirmed.
    let read = view.unconfirmed_to_push(space.space, 4, 6, 64).unwrap();

    assert!(read.is_empty());
    assert_eq!(view.unconfirmed_after(space.space), 0);
}

#[test]
fn a_reopened_view_starts_at_the_beginning() {
    let db = TempDb::new("push-start");
    let mut space = Space::new(A);
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        let changes = received(&mut view, &mut space);
        confirm(&mut view, &space, &changes[..4]);
        read(&mut view, &space);
    }

    let mut view = View::open(&db.0, &lock()).unwrap();

    assert_eq!(view.unconfirmed_after(space.space), 0);
    assert_eq!(read(&mut view, &space), [5, 6]);
}
