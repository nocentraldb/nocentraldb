//! The pairing requests this device challenged, in the table
//! `pairing_challenges` of the member's SQLite file (RFC 0019, "The
//! challenge": "It keeps that invitation and the positions across a
//! restart, until the request closes"; pm, 2026-12-17, NOC-934). For each
//! request id: the sealed request it held when it drew the positions, the
//! invitation that request opened to, when the relay accepted it and when
//! it lapses, the two positions, how many pairs of typed words did not
//! match, and when the device answered, after which the row is the add the
//! device still owes (pm, 2026-12-19, NOC-935). Like `shreds_held`, the
//! table is not computed from the log, so nothing rebuilds it.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::view::{PairingChallengeRecord, View};
use rusqlite::Connection;

use view_support::*;

const R: [u8; 16] = [0xa1; 16];
const S: [u8; 16] = [0xa2; 16];
const T: [u8; 16] = [0xa3; 16];

/// 2026-11-10T12:00:00Z, in milliseconds since the Unix epoch.
const NOON: u64 = 1_794_312_000_000;

fn record(id: [u8; 16], n: u8, posted_at: u64) -> PairingChallengeRecord {
    PairingChallengeRecord {
        request: id,
        sealed: vec![n; 317],
        invitation: vec![n; 150],
        posted_at,
        until: posted_at + 600_000,
        positions: [3, 17],
        wrong_answers: 0,
        answered_at: None,
    }
}

#[test]
fn a_request_this_device_never_challenged_has_no_record() {
    let db = MemDb::new();
    let _keep = db.connect();
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.pairing_challenge(R).unwrap(), None);
    assert!(view.pairing_challenges().unwrap().is_empty());
}

#[test]
fn a_challenge_is_kept_once_and_other_bytes_under_its_id_leave_it() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    assert!(view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap());
    assert_eq!(view.pairing_challenge(R).unwrap(), Some(record(R, 1, NOON)));
    let mut other = record(R, 2, NOON + 1);
    other.positions = [1, 2];
    assert!(!view.keep_pairing_challenge(&other).unwrap());
    assert_eq!(view.pairing_challenge(R).unwrap(), Some(record(R, 1, NOON)));
}

#[test]
fn each_wrong_pair_of_words_is_counted() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
    assert_eq!(view.count_wrong_pairing_answer(R).unwrap(), Some(1));
    assert_eq!(view.count_wrong_pairing_answer(R).unwrap(), Some(2));
    assert_eq!(view.pairing_challenge(R).unwrap().unwrap().wrong_answers, 2);
    // A request it did not challenge has nothing to count.
    assert_eq!(view.count_wrong_pairing_answer(S).unwrap(), None);
}

#[test]
fn challenges_are_listed_in_the_order_they_were_posted_and_forgotten_one_by_one() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.keep_pairing_challenge(&record(S, 2, NOON + 5))
        .unwrap();
    view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
    assert_eq!(
        view.pairing_challenges().unwrap(),
        vec![record(R, 1, NOON), record(S, 2, NOON + 5)]
    );
    view.forget_pairing_challenge(R).unwrap();
    view.forget_pairing_challenge(R).unwrap();
    assert_eq!(view.pairing_challenge(R).unwrap(), None);
    assert_eq!(
        view.pairing_challenges().unwrap(),
        vec![record(S, 2, NOON + 5)]
    );
}

#[test]
fn the_records_outlive_a_close_and_a_database_from_before_gains_the_table() {
    let db = TempDb::new("pairing-challenges");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
        view.count_wrong_pairing_answer(R).unwrap();
    }
    let view = View::open(&db.0, &lock()).unwrap();
    let mut kept = record(R, 1, NOON);
    kept.wrong_answers = 1;
    assert_eq!(view.pairing_challenge(R).unwrap(), Some(kept));
    drop(view);

    Connection::open(&db.0)
        .unwrap()
        .execute_batch("DROP TABLE pairing_challenges")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_challenges().unwrap().is_empty());
}

#[test]
fn a_record_out_of_range_reads_as_a_corrupt_view() {
    let db = TempDb::new("pairing-challenges-corrupt");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
    }
    Connection::open(&db.0)
        .unwrap()
        .execute_batch("UPDATE pairing_challenges SET first = 300")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_challenge(R).is_err());
}

#[test]
fn positions_that_are_not_two_increasing_ones_from_1_to_32_read_as_a_corrupt_view() {
    for (first, second) in [(0, 3), (3, 33), (17, 3), (3, 3)] {
        let db = TempDb::new("pairing-challenges-positions");
        {
            let mut view = View::open(&db.0, &lock()).unwrap();
            view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
        }
        Connection::open(&db.0)
            .unwrap()
            .execute(
                "UPDATE pairing_challenges SET first = ?1, second = ?2",
                [first, second],
            )
            .unwrap();
        let view = View::open(&db.0, &lock()).unwrap();
        assert!(view.pairing_challenge(R).is_err(), "{first} {second}");
        assert!(
            view.pairing_challenges().unwrap().is_empty(),
            "{first} {second}"
        );
    }
}

#[test]
fn a_corrupt_row_is_skipped_by_the_list_and_lapsed_or_unreadable_rows_are_forgotten() {
    let db = TempDb::new("pairing-challenges-sweep");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        // R lapses at NOON + 600_000; S is clean and open; T is corrupt.
        view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
        view.keep_pairing_challenge(&record(S, 2, NOON + 900_000))
            .unwrap();
        view.keep_pairing_challenge(&record(T, 3, NOON + 900_000))
            .unwrap();
    }
    let conn = Connection::open(&db.0).unwrap();
    conn.execute(
        "UPDATE pairing_challenges SET first = 0 WHERE request_id = ?1",
        [T.to_vec()],
    )
    .unwrap();
    let mut view = View::open(&db.0, &lock()).unwrap();
    // The list skips the corrupt row, and one read of it fails alone.
    assert_eq!(
        view.pairing_challenges().unwrap(),
        vec![record(R, 1, NOON), record(S, 2, NOON + 900_000)]
    );
    assert!(view.pairing_challenge(T).is_err());

    // At NOON + 700_000, R lapsed and goes; T's stored until is later, so
    // it stays until then.
    view.forget_lapsed_pairing_challenges(NOON + 700_000)
        .unwrap();
    assert_eq!(view.pairing_challenge(R).unwrap(), None);
    assert!(view.pairing_challenge(S).unwrap().is_some());
    assert!(view.pairing_challenge(T).is_err());
    // Once its until passed, the corrupt row goes too.
    view.forget_lapsed_pairing_challenges(NOON + 1_600_000)
        .unwrap();
    assert_eq!(view.pairing_challenge(T).unwrap(), None);

    // A row whose until cannot be read goes at once.
    view.keep_pairing_challenge(&record(T, 3, NOON + 2_000_000))
        .unwrap();
    conn.execute(
        "UPDATE pairing_challenges SET until = -1 WHERE request_id = ?1",
        [T.to_vec()],
    )
    .unwrap();
    view.forget_lapsed_pairing_challenges(NOON + 1_600_000)
        .unwrap();
    assert_eq!(view.pairing_challenge(T).unwrap(), None);
}

#[test]
fn an_answered_record_outlives_its_until_and_a_restart_until_it_is_forgotten() {
    // The add the device owes the new member (pm, 2026-12-19, NOC-935):
    // marked before the answer goes out, kept past the request's until
    // and across a restart, listed with its invitation, and forgotten only
    // once the member is added.
    let db = TempDb::new("pairing-challenges-answered");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
        view.keep_pairing_challenge(&record(S, 2, NOON)).unwrap();
        assert!(view.answered_pairings().unwrap().is_empty());
        assert!(view.mark_pairing_answered(R, NOON + 5_000).unwrap());
        // A request it did not challenge has nothing to mark.
        assert!(!view.mark_pairing_answered(T, NOON + 5_000).unwrap());
    }
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut answered = record(R, 1, NOON);
    answered.answered_at = Some(NOON + 5_000);
    assert_eq!(view.pairing_challenge(R).unwrap(), Some(answered));
    assert_eq!(view.answered_pairings().unwrap(), vec![(R, vec![1; 150])]);

    // Past the until, the record not answered goes and the answered stays.
    view.forget_lapsed_pairing_challenges(NOON + 700_000)
        .unwrap();
    assert_eq!(view.pairing_challenge(S).unwrap(), None);
    assert_eq!(view.answered_pairings().unwrap(), vec![(R, vec![1; 150])]);

    view.forget_pairing_challenge(R).unwrap();
    assert!(view.answered_pairings().unwrap().is_empty());
}

#[test]
fn an_answered_row_is_listed_whatever_its_other_columns_hold() {
    let db = TempDb::new("pairing-challenges-answered-corrupt");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.keep_pairing_challenge(&record(R, 1, NOON)).unwrap();
        view.mark_pairing_answered(R, NOON + 5_000).unwrap();
    }
    let conn = Connection::open(&db.0).unwrap();
    conn.execute(
        "UPDATE pairing_challenges SET first = 0, until = -1 WHERE request_id = ?1",
        [R.to_vec()],
    )
    .unwrap();
    let mut view = View::open(&db.0, &lock()).unwrap();
    assert!(view.pairing_challenge(R).is_err());
    // An unreadable until does not sweep an answered row.
    view.forget_lapsed_pairing_challenges(NOON).unwrap();
    assert_eq!(view.answered_pairings().unwrap(), vec![(R, vec![1; 150])]);
}
