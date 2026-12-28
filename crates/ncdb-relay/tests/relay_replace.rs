//! RFC 0019, "What the relay checks": a member's new pairing request takes
//! the place of its open request (owner, 2026-12-28, NOC-1049). The relay
//! says which request the new one replaced, so that the followers of that
//! request's mailbox learn it closed; the replaced request is gone, and the
//! new one is challenged and answered as any other.

mod support;

use ncdb_relay::conformance::block_on;
use ncdb_relay::pairing::Status;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::pairing::Replaced;
use ncdb_relay::{ErrorCode, Relay};
use support::mailbox::{
    LIFE, START, device, identity, member, record, relay, sealed_answer, sealed_request, set_now,
};

const PHONE: u8 = 1;
const NEW: u8 = 10;

fn followed() -> (Relay<SqliteStore>, support::TempDir) {
    let (relay, dir) = relay();
    let certificate = device(PHONE, 1).encode();
    block_on(relay.follow_mailbox(member(PHONE), &certificate, &record(1).encode())).unwrap();
    (relay, dir)
}

#[test]
fn a_members_second_request_replaces_its_first() {
    let (relay, _dir) = followed();
    let first = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .expect("the first is posted");
    assert_eq!(first.replaced, None);
    set_now(START + 1000);
    let second = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(2)))
        .expect("the second is posted");
    assert_ne!(second.id, first.id);
    assert_eq!(second.until, START + 1000 + LIFE);
    assert_eq!(
        second.replaced,
        Some(Replaced {
            id: first.id,
            identity: identity(),
            wait: false,
        })
    );
    let open = block_on(relay.open_requests(Some(identity()))).unwrap();
    assert_eq!(open.iter().map(|p| p.id).collect::<Vec<_>>(), [second.id]);
    assert_eq!(open[0].sealed, Some(sealed_request(2)));
    // The first is gone: neither its poster nor a follower reaches it.
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), first.id)),
        Err(ErrorCode::UnknownRequest)
    );
    let challenged =
        block_on(relay.challenge_pairing(Some(identity()), member(PHONE), first.id, [3, 17]));
    assert_eq!(challenged, Err(ErrorCode::UnknownRequest));
}

#[test]
fn the_second_request_is_challenged_and_answered() {
    let (relay, _dir) = followed();
    block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1))).unwrap();
    let second = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(2)))
        .unwrap()
        .id;
    let challenged =
        block_on(relay.challenge_pairing(Some(identity()), member(PHONE), second, [3, 17]));
    assert_eq!(challenged, Ok(member(NEW)));
    let answered = block_on(relay.answer_pairing(
        Some(identity()),
        member(PHONE),
        second,
        Some(sealed_answer(3)),
    ));
    assert_eq!(answered, Ok(member(NEW)));
    assert_eq!(
        block_on(relay.pairing_status(member(NEW), second)),
        Ok(Status::Answered(Some(sealed_answer(3))))
    );
}

#[test]
fn a_request_and_a_wait_replace_each_other() {
    let (relay, _dir) = followed();
    let waiting = block_on(relay.wait_pairing(member(NEW), identity())).unwrap();
    let request = block_on(relay.request_pairing(member(NEW), identity(), sealed_request(1)))
        .expect("a request replaces the wait");
    let wait_replaced = Replaced {
        id: waiting.id,
        identity: identity(),
        wait: true,
    };
    assert_eq!(request.replaced, Some(wait_replaced));
    let again =
        block_on(relay.wait_pairing(member(NEW), identity())).expect("a wait replaces the request");
    let request_replaced = Replaced {
        id: request.id,
        identity: identity(),
        wait: false,
    };
    assert_eq!(again.replaced, Some(request_replaced));
    assert!(
        block_on(relay.open_requests(Some(identity())))
            .unwrap()
            .is_empty()
    );
    for gone in [waiting.id, request.id] {
        assert_eq!(
            block_on(relay.pairing_status(member(NEW), gone)),
            Err(ErrorCode::UnknownRequest)
        );
    }
}
