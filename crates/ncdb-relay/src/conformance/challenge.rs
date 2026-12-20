//! The suite's rules for a pairing request's challenge (RFC 0019, "The
//! challenge" and "In the backend"): a backend sets a request's positions
//! and the member that challenged it only while the request is open and
//! has none, in one atomic step, and closes a challenged request only for
//! that member. [`pairing_conformance_suite!`](crate::pairing_conformance_suite)
//! lists these rules beside the mailbox's.

use super::pairing::{ACCOUNT, LIFE, NOW, OTHER, id, member, open, request, wait};
use super::{Backend, block_on};
use crate::store::pairing::{Challenge, Challenged, Close, PairingState, PairingStore};

const PHONE: u8 = 0xC1;
const LAPTOP: u8 = 0xC2;

fn by(n: u8, positions: [u8; 2]) -> Challenge {
    Challenge {
        positions,
        member: member(n),
    }
}

pub fn a_request_is_challenged_once<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    let challenge =
        |c: Challenge, now| block_on(store.challenge_request(id(1), ACCOUNT, c, now)).unwrap();
    assert_eq!(challenge(by(PHONE, [3, 17]), NOW + 1), Challenged::Taken);
    // Neither another device nor the same one sets other positions.
    assert_eq!(challenge(by(LAPTOP, [1, 2]), NOW + 2), Challenged::Already);
    assert_eq!(challenge(by(PHONE, [4, 5]), NOW + 2), Challenged::Already);
    let held = block_on(backend.connect().pairing(id(1), NOW + 3))
        .unwrap()
        .unwrap();
    assert_eq!(held.challenge, Some(by(PHONE, [3, 17])));
    assert_eq!(held.state, PairingState::Open);
    assert_eq!(held.sealed, Some(vec![1; 317]));
    let open = block_on(store.open_requests(ACCOUNT, NOW + 3)).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].challenge, Some(by(PHONE, [3, 17])));
    // An unchallenged request has none.
    store_unchallenged(backend);
}

/// A request nobody challenged reads without a challenge.
fn store_unchallenged<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(2, ACCOUNT, NOW), NOW);
    let held = block_on(store.pairing(id(2), NOW)).unwrap().unwrap();
    assert_eq!(held.challenge, None);
}

pub fn only_an_open_request_is_challenged<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    for n in 1..=5 {
        open(&store, request(n, ACCOUNT, NOW), NOW);
    }
    open(&store, wait(6, ACCOUNT, NOW), NOW);
    let anyone = member(0xD0);
    let answer = Close::Answer(vec![0xAA; 398]);
    assert!(block_on(store.close_request(id(1), ACCOUNT, anyone, answer, NOW)).unwrap());
    assert!(block_on(store.close_request(id(2), ACCOUNT, anyone, Close::Decline, NOW)).unwrap());
    assert!(
        block_on(store.withdraw(id(3), member(3), NOW))
            .unwrap()
            .is_some()
    );
    let challenge = |n, identity, now| {
        block_on(store.challenge_request(id(n), identity, by(PHONE, [3, 17]), now)).unwrap()
    };
    assert_eq!(challenge(1, ACCOUNT, NOW + 1), Challenged::NotOpen);
    assert_eq!(challenge(2, ACCOUNT, NOW + 1), Challenged::NotOpen);
    assert_eq!(challenge(3, ACCOUNT, NOW + 1), Challenged::NotOpen);
    // Another mailbox's, a wait, an unknown id and a lapsed request.
    assert_eq!(challenge(4, OTHER, NOW + 1), Challenged::NotOpen);
    assert_eq!(challenge(6, ACCOUNT, NOW + 1), Challenged::NotOpen);
    assert_eq!(challenge(9, ACCOUNT, NOW + 1), Challenged::NotOpen);
    assert_eq!(challenge(5, ACCOUNT, NOW + LIFE), Challenged::NotOpen);
    for n in [4, 6] {
        let held = block_on(store.pairing(id(n), NOW + 1)).unwrap().unwrap();
        assert_eq!(held.challenge, None);
    }
}

pub fn a_challenged_request_closes_only_for_its_challenger<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    open(&store, request(2, ACCOUNT, NOW), NOW);
    let set = |n| block_on(store.challenge_request(id(n), ACCOUNT, by(PHONE, [3, 17]), NOW));
    assert_eq!(set(1).unwrap(), Challenged::Taken);
    assert_eq!(set(2).unwrap(), Challenged::Taken);
    let close = |n, who, close| {
        block_on(store.close_request(id(n), ACCOUNT, member(who), close, NOW + 1)).unwrap()
    };
    let answer = || Close::Answer(vec![0xAB; 398]);
    assert!(!close(1, LAPTOP, answer()));
    assert!(!close(1, LAPTOP, Close::Decline));
    let state = |n| {
        block_on(store.pairing(id(n), NOW + 2))
            .unwrap()
            .unwrap()
            .state
    };
    assert_eq!(state(1), PairingState::Open);
    assert!(close(1, PHONE, answer()));
    assert_eq!(state(1), PairingState::Answered(vec![0xAB; 398]));
    assert!(close(2, PHONE, Close::Decline));
    assert_eq!(state(2), PairingState::Declined);
}

pub fn a_challenge_is_gone_with_its_request<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    let set = |now| block_on(store.challenge_request(id(1), ACCOUNT, by(PHONE, [3, 17]), now));
    assert_eq!(set(NOW).unwrap(), Challenged::Taken);
    let lapse = NOW + LIFE;
    assert_eq!(block_on(store.sweep_pairings(lapse)).unwrap().len(), 1);
    // A request opened again under that id holds no challenge.
    let mut again = request(2, ACCOUNT, lapse);
    again.id = id(1);
    open(&store, again, lapse);
    let held = block_on(store.pairing(id(1), lapse)).unwrap().unwrap();
    assert_eq!(held.member, member(2));
    assert_eq!(held.challenge, None);
    // And so after a withdrawal.
    assert_eq!(set(lapse).unwrap(), Challenged::Taken);
    assert!(
        block_on(store.withdraw(id(1), member(2), lapse))
            .unwrap()
            .is_some()
    );
    let mut third = request(3, ACCOUNT, lapse);
    third.id = id(1);
    open(&store, third, lapse);
    let held = block_on(store.pairing(id(1), lapse)).unwrap().unwrap();
    assert_eq!(held.challenge, None);
}
