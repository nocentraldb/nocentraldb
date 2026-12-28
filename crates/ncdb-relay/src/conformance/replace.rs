//! The suite's rules for a member's new pairing request or wait, which
//! takes the place of its open request or wait (RFC 0019, "What the relay
//! checks"; owner, 2026-12-28, NOC-1049): the backend deletes the open one,
//! with its challenge, and stores the new one in one atomic step, for
//! whichever account the open one was. The replaced one frees its place
//! before the new one counts; a full mailbox stores nothing and keeps the
//! open one.
//! [`pairing_conformance_suite!`](crate::pairing_conformance_suite) lists
//! these rules beside the mailbox's.

use super::pairing::{ACCOUNT, LIFE, NOW, OTHER, id, member, open, request, wait};
use super::{Backend, block_on};
use crate::store::pairing::{
    Challenge, Challenged, MAILBOX_PLACES, NewPairing, Opened, PairingState, PairingStore, Replaced,
};

/// A new request of member `n` to `identity` at `at`, under the id `fresh`.
fn again(n: u8, fresh: u8, identity: [u8; 32], at: u64) -> NewPairing {
    NewPairing {
        id: id(fresh),
        ..request(n, identity, at)
    }
}

fn replaced(n: u8, identity: [u8; 32]) -> Opened {
    Opened::Replaced(Replaced {
        id: id(n),
        identity,
        wait: false,
    })
}

fn replaced_wait(n: u8, identity: [u8; 32]) -> Opened {
    Opened::Replaced(Replaced {
        id: id(n),
        identity,
        wait: true,
    })
}

pub fn a_new_request_replaces_its_members_open_request<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, request(1, ACCOUNT, NOW), NOW), Opened::Opened);
    let challenge = Challenge {
        positions: [3, 17],
        member: member(0xC1),
    };
    assert_eq!(
        block_on(store.challenge_request(id(1), ACCOUNT, challenge, NOW)).unwrap(),
        Challenged::Taken
    );
    assert_eq!(
        open(&store, again(1, 2, ACCOUNT, NOW + 1), NOW + 1),
        replaced(1, ACCOUNT)
    );
    let fresh = backend.connect();
    assert_eq!(block_on(fresh.pairing(id(1), NOW + 1)).unwrap(), None);
    let new = block_on(fresh.pairing(id(2), NOW + 1)).unwrap().unwrap();
    assert_eq!(new.state, PairingState::Open);
    assert_eq!(new.challenge, None);
    assert_eq!(new.until, NOW + 1 + LIFE);
    let open_ones = block_on(fresh.open_requests(ACCOUNT, NOW + 1)).unwrap();
    assert_eq!(open_ones.iter().map(|p| p.id).collect::<Vec<_>>(), [id(2)]);
    // The replaced one is no longer its member's to withdraw; the new one is.
    assert!(
        block_on(fresh.withdraw(id(1), member(1), NOW + 2))
            .unwrap()
            .is_none()
    );
    assert!(
        block_on(fresh.withdraw(id(2), member(1), NOW + 2))
            .unwrap()
            .is_some()
    );
}

pub fn a_new_request_replaces_one_for_another_account<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, request(1, OTHER, NOW), NOW), Opened::Opened);
    assert_eq!(
        open(&store, again(1, 2, ACCOUNT, NOW + 1), NOW + 1),
        replaced(1, OTHER)
    );
    assert!(
        block_on(store.open_requests(OTHER, NOW + 1))
            .unwrap()
            .is_empty()
    );
    assert!(block_on(store.pairing(id(2), NOW + 1)).unwrap().is_some());
    // The other account's mailbox has all its places again.
    for n in 0..MAILBOX_PLACES as u8 {
        let pairing = request(0x10 + n, OTHER, NOW + 2);
        assert_eq!(open(&store, pairing, NOW + 2), Opened::Opened);
    }
}

pub fn a_replaced_request_frees_its_place_in_a_full_mailbox<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    for n in 1..=MAILBOX_PLACES as u8 {
        assert_eq!(open(&store, request(n, ACCOUNT, NOW), NOW), Opened::Opened);
    }
    assert_eq!(
        open(&store, again(1, 0x20, ACCOUNT, NOW + 1), NOW + 1),
        replaced(1, ACCOUNT)
    );
    let open_ones = block_on(store.open_requests(ACCOUNT, NOW + 1)).unwrap();
    assert_eq!(open_ones.len(), MAILBOX_PLACES);
    assert!(open_ones.iter().any(|p| p.id == id(0x20)));
    assert!(open_ones.iter().all(|p| p.id != id(1)));
}

pub fn a_full_mailbox_keeps_the_open_request<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, request(1, OTHER, NOW), NOW), Opened::Opened);
    for n in 2..=MAILBOX_PLACES as u8 + 1 {
        assert_eq!(open(&store, request(n, ACCOUNT, NOW), NOW), Opened::Opened);
    }
    assert_eq!(
        open(&store, again(1, 0x20, ACCOUNT, NOW + 1), NOW + 1),
        Opened::MailboxFull {
            oldest_until: NOW + LIFE
        }
    );
    assert_eq!(block_on(store.pairing(id(0x20), NOW + 1)).unwrap(), None);
    let kept = block_on(store.pairing(id(1), NOW + 1)).unwrap().unwrap();
    assert_eq!(kept.state, PairingState::Open);
    assert_eq!(
        block_on(store.open_requests(OTHER, NOW + 1)).unwrap().len(),
        1
    );
}

pub fn a_new_request_replaces_an_open_wait<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, wait(1, OTHER, NOW), NOW), Opened::Opened);
    assert_eq!(
        open(&store, again(1, 2, ACCOUNT, NOW + 1), NOW + 1),
        replaced_wait(1, OTHER)
    );
    assert_eq!(block_on(store.pairing(id(1), NOW + 1)).unwrap(), None);
    let new = block_on(store.pairing(id(2), NOW + 1)).unwrap().unwrap();
    assert_eq!((new.wait, new.state), (false, PairingState::Open));
    // The wait is no longer its member's to answer.
    let answered = block_on(store.answer_wait(OTHER, member(1), vec![7; 398], NOW + 2));
    assert_eq!(answered.unwrap(), None);
}

pub fn a_new_wait_replaces_an_open_request<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, request(1, ACCOUNT, NOW), NOW), Opened::Opened);
    let waiting = NewPairing {
        id: id(2),
        ..wait(1, OTHER, NOW + 1)
    };
    assert_eq!(open(&store, waiting, NOW + 1), replaced(1, ACCOUNT));
    assert!(
        block_on(store.open_requests(ACCOUNT, NOW + 1))
            .unwrap()
            .is_empty()
    );
    let new = block_on(store.pairing(id(2), NOW + 1)).unwrap().unwrap();
    assert_eq!((new.wait, new.state), (true, PairingState::Open));
}

pub fn a_new_wait_replaces_an_open_wait<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, wait(1, ACCOUNT, NOW), NOW), Opened::Opened);
    let waiting = NewPairing {
        id: id(2),
        ..wait(1, ACCOUNT, NOW + 1)
    };
    assert_eq!(open(&store, waiting, NOW + 1), replaced_wait(1, ACCOUNT));
    assert_eq!(block_on(store.pairing(id(1), NOW + 1)).unwrap(), None);
    // The new wait is the one an answer reaches.
    let answered = block_on(store.answer_wait(ACCOUNT, member(1), vec![7; 398], NOW + 2));
    assert_eq!(answered.unwrap(), Some(id(2)));
}
