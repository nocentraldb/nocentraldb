//! RFC 0019, "The challenge" and "What the relay checks": a follower of the
//! account's mailbox challenges an open request once, the new device reads
//! the positions with `pairing-status`, and from then on only the member
//! that challenged it answers or declines it. An answer needs a challenge;
//! a decline does not (pm, 2026-12-17, NOC-934).

mod support;

use ncdb_core::ids::MemberId;
use ncdb_relay::conformance::block_on;
use ncdb_relay::pairing::Status;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::pairing::{Challenge, RequestId};
use ncdb_relay::{ErrorCode, Relay};
use support::mailbox::{
    LIFE, START, device, identity, member, record, relay, sealed_answer, sealed_request, set_now,
};

const PHONE: u8 = 1;
const LAPTOP: u8 = 2;
const NEW: u8 = 10;

/// The relay holds the account's mailbox record, and the new device posted
/// a request: its id.
fn posted() -> (Relay<SqliteStore>, support::TempDir, RequestId) {
    let (relay, dir) = relay();
    let certificate = device(PHONE, 1).encode();
    block_on(relay.follow_mailbox(member(PHONE), &certificate, &record(1).encode())).unwrap();
    let id = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .unwrap()
        .id;
    (relay, dir, id)
}

fn challenge(
    relay: &Relay<SqliteStore>,
    following: Option<[u8; 32]>,
    who: u8,
    id: RequestId,
    positions: [u8; 2],
) -> Result<MemberId, ErrorCode> {
    block_on(relay.challenge_pairing(following, member(who), id, positions))
}

fn answer(
    relay: &Relay<SqliteStore>,
    who: u8,
    id: RequestId,
    sealed: Option<Vec<u8>>,
) -> Result<MemberId, ErrorCode> {
    block_on(relay.answer_pairing(Some(identity()), member(who), id, sealed))
}

#[test]
fn the_first_challenge_is_taken_and_the_poster_reads_its_positions() {
    let (relay, _dir, id) = posted();
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Open {
            until: START + LIFE,
            positions: None,
        })
    );
    // It returns the poster, to whose connections `pairing-challenge` goes.
    assert_eq!(
        challenge(&relay, Some(identity()), PHONE, id, [3, 17]),
        Ok(member(NEW))
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Open {
            until: START + LIFE,
            positions: Some([3, 17]),
        })
    );
    let open = block_on(relay.open_requests(Some(identity()))).unwrap();
    assert_eq!(
        open[0].challenge,
        Some(Challenge {
            positions: [3, 17],
            member: member(PHONE),
        })
    );
}

#[test]
fn a_second_challenge_is_not_allowed_even_from_the_same_member() {
    let (relay, _dir, id) = posted();
    challenge(&relay, Some(identity()), PHONE, id, [3, 17]).unwrap();
    for who in [LAPTOP, PHONE] {
        assert_eq!(
            challenge(&relay, Some(identity()), who, id, [1, 2]),
            Err(ErrorCode::NotAllowed)
        );
    }
    let status = block_on(relay.pairing_status(member(NEW), id)).unwrap();
    assert_eq!(
        status,
        Status::Open {
            until: START + LIFE,
            positions: Some([3, 17]),
        }
    );
}

#[test]
fn only_a_follower_of_the_account_challenges() {
    let (relay, _dir, id) = posted();
    assert_eq!(
        challenge(&relay, None, PHONE, id, [3, 17]),
        Err(ErrorCode::NotAllowed)
    );
    assert_eq!(
        challenge(&relay, Some([0x33; 32]), PHONE, id, [3, 17]),
        Err(ErrorCode::UnknownRequest)
    );
}

#[test]
fn positions_of_another_shape_are_malformed() {
    let (relay, _dir, id) = posted();
    for bad in [[0, 3], [3, 33], [17, 3], [3, 3]] {
        assert_eq!(
            challenge(&relay, Some(identity()), PHONE, id, bad),
            Err(ErrorCode::Malformed)
        );
    }
    // None of them took the request.
    assert!(challenge(&relay, Some(identity()), PHONE, id, [1, 32]).is_ok());
}

#[test]
fn a_closed_lapsed_or_unknown_request_is_unknown() {
    let (relay, _dir, answered) = posted();
    challenge(&relay, Some(identity()), PHONE, answered, [3, 17]).unwrap();
    answer(&relay, PHONE, answered, Some(sealed_answer(2))).unwrap();
    let declined = block_on(relay.request_pairing(member(NEW + 1), identity(), sealed_request(2)))
        .unwrap()
        .id;
    answer(&relay, PHONE, declined, None).unwrap();
    let withdrawn = block_on(relay.request_pairing(member(NEW + 2), identity(), sealed_request(3)))
        .unwrap()
        .id;
    block_on(relay.withdraw_pairing(member(NEW + 2), withdrawn)).unwrap();
    let wait = block_on(relay.wait_pairing(member(NEW + 3), identity()))
        .unwrap()
        .id;
    for id in [answered, declined, withdrawn, wait, RequestId([0; 16])] {
        assert_eq!(
            challenge(&relay, Some(identity()), LAPTOP, id, [3, 17]),
            Err(ErrorCode::UnknownRequest)
        );
    }
    let lapsing = block_on(relay.request_pairing(member(NEW + 4), identity(), sealed_request(4)))
        .unwrap()
        .id;
    set_now(START + LIFE);
    assert_eq!(
        challenge(&relay, Some(identity()), LAPTOP, lapsing, [3, 17]),
        Err(ErrorCode::UnknownRequest)
    );
}

#[test]
fn an_answer_needs_a_challenge_and_a_decline_does_not() {
    let (relay, _dir, id) = posted();
    assert_eq!(
        answer(&relay, PHONE, id, Some(sealed_answer(2))),
        Err(ErrorCode::NotAllowed)
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Open {
            until: START + LIFE,
            positions: None,
        })
    );
    // Any follower may decline a request nobody challenged.
    assert_eq!(answer(&relay, LAPTOP, id, None), Ok(member(NEW)));
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Answered(None))
    );
}

#[test]
fn only_the_challenger_answers_or_declines_a_challenged_request() {
    let (relay, _dir, id) = posted();
    challenge(&relay, Some(identity()), PHONE, id, [3, 17]).unwrap();
    assert_eq!(
        answer(&relay, LAPTOP, id, Some(sealed_answer(2))),
        Err(ErrorCode::NotAllowed)
    );
    assert_eq!(answer(&relay, LAPTOP, id, None), Err(ErrorCode::NotAllowed));
    assert_eq!(
        answer(&relay, PHONE, id, Some(sealed_answer(2))),
        Ok(member(NEW))
    );
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), id)),
        Ok(Status::Answered(Some(sealed_answer(2))))
    );
    // A second request, which the challenger declines.
    let second = block_on(relay.request_pairing(member(NEW + 1), identity(), sealed_request(2)))
        .unwrap()
        .id;
    challenge(&relay, Some(identity()), PHONE, second, [5, 6]).unwrap();
    assert_eq!(answer(&relay, PHONE, second, None), Ok(member(NEW + 1)));
}
