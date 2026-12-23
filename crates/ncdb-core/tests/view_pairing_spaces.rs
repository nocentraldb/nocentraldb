//! The spaces, each with its role, that the person chose for an agent this
//! device answered through the pairing mailbox, in the table
//! `pairing_spaces` of the member's SQLite file beside
//! `pairing_challenges` (RFC 0010, "Pairing the same member again":
//! "before it sends the answer, the device keeps the add, and once the
//! relay took the answer, it tries the add again on its next open";
//! NOC-925, NOC-929, NOC-1004). Like `pairing_challenges`, the table is
//! not computed from the log, so nothing rebuilds it.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::membership::Role;
use ncdb_core::view::{PairingChallengeRecord, View};
use rusqlite::Connection;

use view_support::*;

const R: [u8; 16] = [0xa1; 16];
const S: [u8; 16] = [0xa2; 16];

const P: [u8; 16] = [0xb1; 16];
const Q: [u8; 16] = [0xb2; 16];

/// 2026-11-10T12:00:00Z, in milliseconds since the Unix epoch.
const NOON: u64 = 1_794_312_000_000;

fn record(id: [u8; 16], posted_at: u64) -> PairingChallengeRecord {
    PairingChallengeRecord {
        request: id,
        sealed: vec![1; 317],
        invitation: vec![1; 150],
        posted_at,
        until: posted_at + 600_000,
        positions: [3, 17],
        wrong_answers: 0,
        answered_at: None,
    }
}

#[test]
fn a_request_with_no_spaces_kept_has_none() {
    let db = MemDb::new();
    let _keep = db.connect();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_spaces(R).unwrap().is_empty());
}

#[test]
fn the_spaces_are_kept_in_their_order_with_their_roles_and_replaced_as_a_whole() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.keep_pairing_challenge(&record(R, NOON)).unwrap();
    view.keep_pairing_spaces(R, &[(Q, Role::Reader), (P, Role::Writer)])
        .unwrap();
    assert_eq!(
        view.pairing_spaces(R).unwrap(),
        vec![(Q, Role::Reader), (P, Role::Writer)]
    );
    // Another request's spaces are its own.
    assert!(view.pairing_spaces(S).unwrap().is_empty());
    view.keep_pairing_spaces(R, &[(P, Role::Admin)]).unwrap();
    assert_eq!(view.pairing_spaces(R).unwrap(), vec![(P, Role::Admin)]);
    view.keep_pairing_spaces(R, &[]).unwrap();
    assert!(view.pairing_spaces(R).unwrap().is_empty());
}

#[test]
fn forgetting_the_challenge_forgets_its_spaces() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.keep_pairing_challenge(&record(R, NOON)).unwrap();
    view.keep_pairing_challenge(&record(S, NOON)).unwrap();
    view.keep_pairing_spaces(R, &[(P, Role::Writer)]).unwrap();
    view.keep_pairing_spaces(S, &[(Q, Role::Reader)]).unwrap();
    view.forget_pairing_challenge(R).unwrap();
    assert!(view.pairing_spaces(R).unwrap().is_empty());
    assert_eq!(view.pairing_spaces(S).unwrap(), vec![(Q, Role::Reader)]);
}

#[test]
fn a_lapsed_challenge_forgets_its_spaces_and_an_answered_one_keeps_them() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.keep_pairing_challenge(&record(R, NOON)).unwrap();
    view.keep_pairing_challenge(&record(S, NOON)).unwrap();
    view.keep_pairing_spaces(R, &[(P, Role::Writer)]).unwrap();
    view.keep_pairing_spaces(S, &[(Q, Role::Reader)]).unwrap();
    view.mark_pairing_answered(S, NOON + 1).unwrap();
    view.forget_lapsed_pairing_challenges(NOON + 600_000)
        .unwrap();
    assert!(view.pairing_spaces(R).unwrap().is_empty());
    assert_eq!(view.pairing_spaces(S).unwrap(), vec![(Q, Role::Reader)]);
}

#[test]
fn the_spaces_outlive_a_close_and_a_database_from_before_gains_the_table() {
    let db = TempDb::new("pairing-spaces");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.keep_pairing_challenge(&record(R, NOON)).unwrap();
        view.keep_pairing_spaces(R, &[(P, Role::Writer)]).unwrap();
    }
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.pairing_spaces(R).unwrap(), vec![(P, Role::Writer)]);
    drop(view);

    Connection::open(&db.0)
        .unwrap()
        .execute_batch("DROP TABLE pairing_spaces")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_spaces(R).unwrap().is_empty());
}

#[test]
fn a_space_or_role_that_does_not_read_reads_as_a_corrupt_view() {
    let db = TempDb::new("pairing-spaces-corrupt");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.keep_pairing_challenge(&record(R, NOON)).unwrap();
        view.keep_pairing_spaces(R, &[(P, Role::Writer)]).unwrap();
    }
    Connection::open(&db.0)
        .unwrap()
        .execute_batch("UPDATE pairing_spaces SET role = 9")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_spaces(R).is_err());
    drop(view);

    Connection::open(&db.0)
        .unwrap()
        .execute_batch("UPDATE pairing_spaces SET role = 2, space_id = x'01'")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_spaces(R).is_err());
}
