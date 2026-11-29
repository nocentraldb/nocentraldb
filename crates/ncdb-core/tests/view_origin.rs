//! How the database came to the account it is in (RFC 0010, "The account
//! space"; Carsten, 2026-11-29, NOC-586): the table `origin` beside the
//! log keeps one value, "created", "paired" or "recovered". Like `joined`,
//! no fold computes it, so neither a reopen nor folding the log again
//! drops it.

mod support;

#[path = "support/space.rs"]
mod space;
#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::checks::SealChecks;
use ncdb_core::ids::SpaceId;
use ncdb_core::model_lock::ModelLock;
use ncdb_core::view::{Origin, View};

use view_support::*;

#[test]
fn a_database_keeps_no_origin_until_it_is_set() {
    let view = View::open_in_memory(&lock()).unwrap();
    assert_eq!(view.origin().unwrap(), None);
}

#[test]
fn each_origin_reads_back_as_it_was_set() {
    for origin in [Origin::Created, Origin::Paired, Origin::Recovered] {
        let mut view = View::open_in_memory(&lock()).unwrap();
        view.set_origin(origin).unwrap();
        assert_eq!(view.origin().unwrap(), Some(origin));
    }
}

#[test]
fn setting_it_again_keeps_one_value() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    view.set_origin(Origin::Created).unwrap();
    view.set_origin(Origin::Paired).unwrap();
    assert_eq!(view.origin().unwrap(), Some(Origin::Paired));
}

/// A pairing whose key record could not be saved forgets what it kept.
#[test]
fn a_cleared_origin_reads_as_none() {
    let mut view = View::open_in_memory(&lock()).unwrap();
    view.set_origin(Origin::Paired).unwrap();
    view.clear_origin().unwrap();
    assert_eq!(view.origin().unwrap(), None);
}

#[test]
fn the_names_are_those_of_the_sdks() {
    assert_eq!(Origin::Created.as_str(), "created");
    assert_eq!(Origin::Paired.as_str(), "paired");
    assert_eq!(Origin::Recovered.as_str(), "recovered");
}

#[test]
fn the_origin_survives_a_reopen() {
    let db = TempDb::new("origin");
    let lock = lock();
    {
        let mut view = View::open(&db.0, &lock).unwrap();
        view.set_origin(Origin::Recovered).unwrap();
    }
    let view = View::open(&db.0, &lock).unwrap();
    assert_eq!(view.origin().unwrap(), Some(Origin::Recovered));
}

fn older() -> ModelLock {
    let mut lock = lock();
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.remove(RANK).unwrap();
    task.indexes
        .retain(|_, index| index.fields.iter().all(|f| f.field != RANK));
    lock.model.version -= 1;
    lock
}

fn checks_for(space: SpaceId) -> SealChecks {
    SealChecks::new(space, space::key(2))
}

/// Folding the log again for a changed model drops and rebuilds the view's
/// tables; the origin is no part of the view and stays.
#[test]
fn folding_the_log_again_keeps_the_origin() {
    let db = TempDb::new("origin-refold");
    let mut view = View::open_with(&db.0, &older(), checks_for).unwrap();
    view.set_origin(Origin::Paired).unwrap();
    drop(view);

    let view = View::open_with(&db.0, &lock(), checks_for).unwrap();
    assert!(view.model().collections[TASK].contains_key(RANK));
    assert_eq!(view.origin().unwrap(), Some(Origin::Paired));
}
