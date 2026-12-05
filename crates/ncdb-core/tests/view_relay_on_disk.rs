//! What a closed database on disk holds of its relay, read without its
//! lock and without its keys (NOC-531): whether a relay ever answered it,
//! and how many changes of its log no relay confirmed. Deleting a database
//! reads it first, so that it never deletes changes that exist only on
//! this device without the app asking for it.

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
use ncdb_core::view::{RelayState, View, relay_state_at};

use space::Space;
use view_support::*;

/// The space's creator.
const A: u8 = 1;
/// The member whose view this is: a writer, with the space key.
const B: u8 = 2;

/// B's view after the control changes that make B a writer and two tasks:
/// the changes in local order.
fn received(view: &mut View, space: &mut Space) -> Vec<Change> {
    let mut checks = SealChecks::new(space.space, space::key(B));
    let genesis = space.genesis.clone();
    let add = space.add(A, B, Role::Writer, &[&genesis]);
    let envelope = space.envelope(A, B, &[&add]);
    let first = space.sealed(A, vec![field_op::create(ObjectId([1; 16]), TASK)]);
    let second = space.sealed(B, vec![field_op::create(ObjectId([2; 16]), TASK)]);
    let changes = vec![genesis, add, envelope, first, second];
    for change in &changes {
        view.receive(change.bytes(), &mut checks).unwrap();
    }
    changes
}

#[test]
fn a_database_no_relay_answered_has_not_reached_one() {
    let db = TempDb::new("on-disk-local");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    drop(view);
    assert_eq!(
        relay_state_at(&db.0).unwrap(),
        RelayState {
            reached: false,
            unconfirmed: changes.len() as u64,
        }
    );
}

#[test]
fn a_database_whose_changes_the_relay_all_confirmed_has_none_unconfirmed() {
    let db = TempDb::new("on-disk-confirmed");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    view.set_relay_epoch([7; 16]).unwrap();
    for (position, change) in changes.iter().enumerate() {
        view.confirm(space.space, change.id(), position as u64 + 1)
            .unwrap();
    }
    drop(view);
    assert_eq!(
        relay_state_at(&db.0).unwrap(),
        RelayState {
            reached: true,
            unconfirmed: 0,
        }
    );
}

#[test]
fn a_change_the_relay_refused_or_has_not_confirmed_counts_as_unconfirmed() {
    let db = TempDb::new("on-disk-unconfirmed");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut space = Space::new(A);
    let changes = received(&mut view, &mut space);
    view.set_relay_epoch([7; 16]).unwrap();
    for (position, change) in changes[..3].iter().enumerate() {
        view.confirm(space.space, change.id(), position as u64 + 1)
            .unwrap();
    }
    view.refuse(space.space, changes[3].id(), "not_allowed")
        .unwrap();
    drop(view);
    assert_eq!(
        relay_state_at(&db.0).unwrap(),
        RelayState {
            reached: true,
            unconfirmed: 2,
        }
    );
}

#[test]
fn reading_the_state_changes_nothing_a_reopen_sees() {
    let db = TempDb::new("on-disk-reopen");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut space = Space::new(A);
    received(&mut view, &mut space);
    drop(view);
    relay_state_at(&db.0).unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.relay_epoch().unwrap(), None);
    assert_eq!(view.unconfirmed(space.space).unwrap().len(), 5);
}
