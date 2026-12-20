//! RFC 0019, "Who reads and who posts", "How long a request lives" and "In
//! the protocol": requests and waits, their limits, who may answer them,
//! and what becomes of them. Any authenticated member may post; only a
//! connection that follows the account's mailbox may answer.

mod support;

use ncdb_relay::conformance::block_on;
use ncdb_relay::pairing::{PairingError, Status};
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::pairing::RequestId;
use ncdb_relay::{ErrorCode, Relay};
use support::mailbox::{
    LIFE, START, device, identity, member, record, relay, sealed_answer, sealed_request, set_now,
};

const PHONE: u8 = 1;
const NEW: u8 = 10;

/// The relay holds the account's mailbox record: its phone followed.
fn followed() -> (Relay<SqliteStore>, support::TempDir) {
    let (relay, dir) = relay();
    let certificate = device(PHONE, 1).encode();
    block_on(relay.follow_mailbox(member(PHONE), &certificate, &record(1).encode())).unwrap();
    (relay, dir)
}

/// The phone challenges the request, which an answer needs (RFC 0019,
/// "The challenge").
fn challenge(relay: &Relay<SqliteStore>, id: RequestId) {
    block_on(relay.challenge_pairing(Some(identity()), member(PHONE), id, [3, 17])).unwrap();
}

fn rate_limited(retry_after: Option<u64>) -> PairingError {
    PairingError {
        code: ErrorCode::RateLimited,
        retry_after,
    }
}

fn code(code: ErrorCode) -> PairingError {
    PairingError {
        code,
        retry_after: None,
    }
}

#[test]
fn a_request_is_posted_for_10_minutes_and_reaches_the_followers() {
    let (relay, _dir) = followed();
    let posted = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .expect("posted");
    assert_eq!(posted.until, START + LIFE);
    let open = block_on(relay.open_requests(Some(identity()))).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, posted.id);
    assert_eq!(open[0].member, member(NEW));
    assert_eq!(open[0].posted_at, START);
    assert_eq!(open[0].sealed, Some(sealed_request(1)));
    // Only a follower reads them.
    assert_eq!(
        block_on(relay.open_requests(None)),
        Err(ErrorCode::NotAllowed)
    );
}

#[test]
fn a_request_needs_the_accounts_record() {
    let (relay, _dir) = relay();
    let posted = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)));
    assert_eq!(posted, Err(code(ErrorCode::UnknownMailbox)));
    // A wait needs no record.
    assert!(block_on(relay.wait_pairing(member(NEW), identity())).is_ok());
}

#[test]
fn sealed_bytes_of_another_length_are_malformed() {
    let (relay, _dir) = followed();
    let posted = block_on(relay.request_pairing(member(NEW), identity(), vec![1; 316]));
    assert_eq!(posted, Err(code(ErrorCode::Malformed)));
    let posted = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)));
    let id = posted.unwrap().id;
    let answered =
        block_on(relay.answer_pairing(Some(identity()), member(PHONE), id, Some(vec![1; 399])));
    assert_eq!(answered, Err(ErrorCode::Malformed));
    block_on(relay.wait_pairing(member(NEW + 1), identity())).unwrap();
    let sent = block_on(relay.send_pairing(Some(identity()), member(NEW + 1), vec![1; 397]));
    assert_eq!(sent, Err(ErrorCode::Malformed));
}

#[test]
fn a_member_holds_one_open_request_or_wait() {
    let (relay, _dir) = followed();
    block_on(relay.wait_pairing(member(NEW), identity())).unwrap();
    let again = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)));
    assert_eq!(again, Err(rate_limited(None)));
}

#[test]
fn a_ninth_open_one_waits_until_the_oldest_lapses() {
    let (relay, _dir) = followed();
    for n in 0..8 {
        set_now(START + u64::from(n) * 1000);
        block_on(relay.wait_pairing(member(NEW + n), identity())).unwrap();
    }
    set_now(START + 60_500);
    let ninth = block_on(relay.request_pairing(member(NEW + 8), identity(), sealed_request(9)));
    // The oldest lapses at START + LIFE: 539.5 seconds from now, rounded up.
    assert_eq!(ninth, Err(rate_limited(Some(540))));
    set_now(START + LIFE);
    assert!(
        block_on(relay.request_pairing(member(NEW + 8), identity(), sealed_request(9))).is_ok()
    );
}

#[test]
fn a_follower_answers_a_request_once_and_its_poster_reads_the_answer() {
    let (relay, _dir) = followed();
    let id = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Open {
            until: START + LIFE,
            positions: None,
        })
    );
    challenge(&relay, id);
    let answered =
        block_on(relay.answer_pairing(Some(identity()), member(PHONE), id, Some(sealed_answer(2))));
    assert_eq!(answered, Ok(member(NEW)));
    assert_eq!(
        block_on(relay.answer_pairing(Some(identity()), member(PHONE), id, None)),
        Err(ErrorCode::UnknownRequest)
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Answered(Some(sealed_answer(2))))
    );
    assert!(
        block_on(relay.open_requests(Some(identity())))
            .unwrap()
            .is_empty()
    );
    // Another member asks about a request it did not post.
    assert_eq!(
        block_on(relay.pairing_status(member(NEW + 1), id)),
        Err(ErrorCode::UnknownRequest)
    );
}

#[test]
fn only_a_follower_of_the_account_answers() {
    let (relay, _dir) = followed();
    let id = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    let answer = || Some(sealed_answer(2));
    assert_eq!(
        block_on(relay.answer_pairing(None, member(PHONE), id, answer())),
        Err(ErrorCode::NotAllowed)
    );
    assert_eq!(
        block_on(relay.answer_pairing(Some([0x33; 32]), member(PHONE), id, answer())),
        Err(ErrorCode::UnknownRequest)
    );
    block_on(relay.wait_pairing(member(NEW + 1), identity())).unwrap();
    assert_eq!(
        block_on(relay.send_pairing(None, member(NEW + 1), sealed_answer(3))),
        Err(ErrorCode::NotAllowed)
    );
}

#[test]
fn a_declined_request_tells_its_poster_without_bytes() {
    let (relay, _dir) = followed();
    let id = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    assert_eq!(
        block_on(relay.answer_pairing(Some(identity()), member(PHONE), id, None)),
        Ok(member(NEW))
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Answered(None))
    );
    // Its member may post again.
    assert!(block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1))).is_ok());
}

#[test]
fn a_wait_is_answered_by_member_id_and_closes() {
    let (relay, _dir) = followed();
    let id = block_on(relay.wait_pairing(member(NEW), identity()))
        .unwrap()
        .id;
    assert!(
        block_on(relay.open_requests(Some(identity())))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        block_on(relay.send_pairing(Some(identity()), member(NEW), sealed_answer(4))),
        Ok(id)
    );
    assert_eq!(
        block_on(relay.send_pairing(Some(identity()), member(NEW), sealed_answer(4))),
        Err(ErrorCode::UnknownRequest)
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Answered(Some(sealed_answer(4))))
    );
}

#[test]
fn a_withdrawn_or_lapsed_request_is_unknown() {
    let (relay, _dir) = followed();
    let first = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    assert_eq!(
        block_on(relay.withdraw_pairing(member(NEW + 1), first)).map(|p| p.id),
        Err(ErrorCode::UnknownRequest)
    );
    assert_eq!(
        block_on(relay.withdraw_pairing(member(NEW), first)).map(|p| p.id),
        Ok(first)
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), first)),
        Err(ErrorCode::UnknownRequest)
    );
    let second = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    assert_ne!(first, second);
    set_now(START + LIFE);
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), second)),
        Err(ErrorCode::UnknownRequest)
    );
    assert_eq!(
        block_on(relay.answer_pairing(
            Some(identity()),
            member(PHONE),
            second,
            Some(sealed_answer(2))
        )),
        Err(ErrorCode::UnknownRequest)
    );
    let unknown = RequestId([0; 16]);
    assert_eq!(
        block_on(relay.withdraw_pairing(member(NEW), unknown)).map(|p| p.id),
        Err(ErrorCode::UnknownRequest)
    );
}

#[test]
fn a_sweep_deletes_what_lapsed_by_the_relays_clock() {
    let (relay, _dir) = followed();
    let id = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    set_now(START + LIFE - 1);
    assert!(block_on(relay.sweep_pairings()).unwrap().is_empty());
    set_now(START + LIFE);
    let lapsed = block_on(relay.sweep_pairings()).unwrap();
    assert_eq!(lapsed.len(), 1);
    assert_eq!(
        (lapsed[0].id, lapsed[0].open, lapsed[0].wait),
        (id, true, false)
    );
}

#[test]
fn debug_output_holds_no_sealed_bytes() {
    let (relay, _dir) = followed();
    let posted =
        block_on(relay.request_pairing(member(NEW), identity(), sealed_request(0xEE))).unwrap();
    let open = block_on(relay.open_requests(Some(identity()))).unwrap();
    challenge(&relay, posted.id);
    block_on(relay.answer_pairing(
        Some(identity()),
        member(PHONE),
        posted.id,
        Some(sealed_answer(0xDD)),
    ))
    .unwrap();
    let status = block_on(relay.pairing_status(member(NEW), posted.id)).unwrap();
    let shown = format!("{posted:?} {open:?} {status:?}");
    for byte in [0xEE, 0xDD] {
        for rendering in leaked(byte) {
            assert!(!shown.contains(&rendering), "{rendering} in {shown}");
        }
    }
}

/// How twelve sealed bytes would read if a Debug output leaked them: as
/// Rust lists bytes, in hex of either case, and in base64. A run that long
/// does not occur by chance in a random request id, as the digits "238"
/// or a run "eeee" did (NOC-749).
fn leaked(byte: u8) -> [String; 4] {
    let run = [byte; 12];
    let listed = format!("{run:?}");
    let listed = listed.trim_matches(['[', ']']);
    let hex: String = run.iter().map(|b| format!("{b:02x}")).collect();
    let base64 = match byte {
        0xEE => "7u7u7u7u7u7u7u7u",
        0xDD => "3d3d3d3d3d3d3d3d",
        _ => unreachable!("only the bytes this test seals"),
    };
    [
        listed.to_string(),
        hex.to_uppercase(),
        hex,
        base64.to_string(),
    ]
}
