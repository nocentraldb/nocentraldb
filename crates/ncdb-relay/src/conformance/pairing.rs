//! The suite's rules for the pairing mailbox (RFC 0019, "In the backend"),
//! which a backend that implements
//! [`PairingStore`](crate::store::pairing::PairingStore) keeps. Such a
//! backend also calls
//! [`pairing_conformance_suite!`](crate::pairing_conformance_suite).

use ncdb_core::ids::MemberId;

use super::{Backend, block_on};
use crate::store::pairing::{
    Close, MAILBOX_PLACES, NewPairing, Opened, PairingState, PairingStore, RequestId, StoredRecord,
};

/// Writes one `#[test]` per pairing rule of the suite, each on a fresh
/// backend from `$fresh`.
///
/// ```text
/// ncdb_relay::pairing_conformance_suite!(fresh_sqlite_backend);
/// ```
///
/// A backend that needs a service on the machine passes `ignore = "why"`,
/// as for [`conformance_suite!`](crate::conformance_suite).
#[macro_export]
macro_rules! pairing_conformance_suite {
    ($fresh:path) => {
        $crate::pairing_conformance_suite!(@list $fresh; #[test]);
    };
    ($fresh:path, ignore = $reason:literal) => {
        $crate::pairing_conformance_suite!(@list $fresh; #[test] #[ignore = $reason]);
    };
    (@list $fresh:path; $($attr:tt)*) => {
        $crate::conformance_suite!(@tests $fresh; [$($attr)*];
            a_mailbox_record_is_kept_only_when_newer,
            a_member_holds_one_open_pairing_anywhere,
            a_mailbox_holds_eight_open_pairings,
            a_lapsed_pairing_is_gone_and_frees_its_places,
            a_request_closes_once_with_an_answer,
            a_declined_request_keeps_no_sealed_bytes,
            a_request_closes_only_for_its_identity,
            a_wait_is_answered_by_its_member_and_identity,
            open_requests_leave_out_waits_and_closed_ones,
            a_pairing_is_withdrawn_only_by_its_member_while_open,
            a_sweep_deletes_what_lapsed,
            a_mailbox_sweep_deletes_what_lapsed_in_that_mailbox_only,
            a_request_is_challenged_once,
            only_an_open_request_is_challenged,
            a_challenged_request_closes_only_for_its_challenger,
            a_challenge_is_gone_with_its_request,
            a_new_request_replaces_its_members_open_request,
            a_new_request_replaces_one_for_another_account,
            a_replaced_request_frees_its_place_in_a_full_mailbox,
            a_full_mailbox_keeps_the_open_request,
            a_new_request_replaces_an_open_wait,
            a_new_wait_replaces_an_open_request,
            a_new_wait_replaces_an_open_wait,
        );
    };
}

/// The clock of the suite, in milliseconds.
pub(super) const NOW: u64 = 1_700_000_000_000;

/// The lifetime of a pairing in the suite: 10 minutes.
pub(super) const LIFE: u64 = 10 * 60 * 1000;

pub(super) const ACCOUNT: [u8; 32] = [0xA1; 32];
pub(super) const OTHER: [u8; 32] = [0xA2; 32];

pub(super) fn member(n: u8) -> MemberId {
    MemberId([n; 32])
}

pub(super) fn id(n: u8) -> RequestId {
    RequestId([n; 16])
}

/// A request of `member` to `identity`, posted at `at`, its sealed bytes
/// telling it apart.
pub(super) fn request(n: u8, identity: [u8; 32], at: u64) -> NewPairing {
    NewPairing {
        id: id(n),
        identity,
        member: member(n),
        posted_at: at,
        until: at + LIFE,
        sealed: Some(vec![n; 317]),
    }
}

/// A wait of `member` for `identity`.
pub(super) fn wait(n: u8, identity: [u8; 32], at: u64) -> NewPairing {
    NewPairing {
        sealed: None,
        ..request(n, identity, at)
    }
}

pub(super) fn open<S: PairingStore>(store: &S, pairing: NewPairing, now: u64) -> Opened {
    block_on(store.open_pairing(pairing, now)).expect("the backend opens")
}

fn record(number: u64) -> StoredRecord {
    StoredRecord {
        number,
        bytes: vec![number as u8; 200],
    }
}

pub fn a_mailbox_record_is_kept_only_when_newer<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(block_on(store.mailbox_record(ACCOUNT)).unwrap(), None);
    assert!(block_on(store.put_mailbox_record(ACCOUNT, record(2))).unwrap());
    // The same number or a lower one leaves the stored record.
    assert!(!block_on(store.put_mailbox_record(ACCOUNT, record(2))).unwrap());
    assert!(!block_on(store.put_mailbox_record(ACCOUNT, record(1))).unwrap());
    let fresh = backend.connect();
    assert_eq!(
        block_on(fresh.mailbox_record(ACCOUNT)).unwrap(),
        Some(record(2))
    );
    assert!(block_on(fresh.put_mailbox_record(ACCOUNT, record(3))).unwrap());
    assert_eq!(
        block_on(store.mailbox_record(ACCOUNT)).unwrap(),
        Some(record(3))
    );
    assert_eq!(block_on(store.mailbox_record(OTHER)).unwrap(), None);
}

pub fn a_member_holds_one_open_pairing_anywhere<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, request(1, ACCOUNT, NOW), NOW), Opened::Opened);
    // A new one of the same member, here or for another account, takes the
    // open one's place (`replace.rs`), so one stays open.
    let mut waiting = wait(1, ACCOUNT, NOW);
    waiting.id = id(3);
    assert!(matches!(open(&store, waiting, NOW), Opened::Replaced(_)));
    let mut elsewhere = wait(1, OTHER, NOW);
    elsewhere.id = id(2);
    assert!(matches!(open(&store, elsewhere, NOW), Opened::Replaced(_)));
    assert_eq!(block_on(store.pairing(id(1), NOW)).unwrap(), None);
    assert_eq!(block_on(store.pairing(id(3), NOW)).unwrap(), None);
    assert!(block_on(store.pairing(id(2), NOW)).unwrap().is_some());
    // Once it is answered, it is no longer open, and nothing is replaced.
    let answered = block_on(store.answer_wait(OTHER, member(1), vec![0xAA; 398], NOW)).unwrap();
    assert_eq!(answered, Some(id(2)));
    let mut later = wait(1, OTHER, NOW + 1);
    later.id = id(4);
    assert_eq!(open(&store, later, NOW + 1), Opened::Opened);
}

pub fn a_mailbox_holds_eight_open_pairings<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    for n in 0..MAILBOX_PLACES as u8 {
        let at = NOW + u64::from(n);
        let pairing = match n % 2 {
            0 => request(n + 1, ACCOUNT, at),
            _ => wait(n + 1, ACCOUNT, at),
        };
        assert_eq!(open(&store, pairing, at), Opened::Opened);
    }
    let ninth = request(9, ACCOUNT, NOW + 100);
    assert_eq!(
        open(&backend.connect(), ninth, NOW + 100),
        Opened::MailboxFull {
            oldest_until: NOW + LIFE
        }
    );
    assert_eq!(block_on(store.pairing(id(9), NOW + 100)).unwrap(), None);
    // Another account's mailbox has its own places.
    assert_eq!(
        open(&store, request(10, OTHER, NOW + 100), NOW + 100),
        Opened::Opened
    );
    // A declined one frees its place.
    assert!(
        block_on(store.close_request(id(1), ACCOUNT, member(0xD0), Close::Decline, NOW + 101))
            .unwrap()
    );
    assert_eq!(
        open(&store, request(9, ACCOUNT, NOW + 102), NOW + 102),
        Opened::Opened
    );
}

pub fn a_lapsed_pairing_is_gone_and_frees_its_places<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    assert_eq!(open(&store, request(1, ACCOUNT, NOW), NOW), Opened::Opened);
    let lapse = NOW + LIFE;
    assert!(block_on(store.pairing(id(1), lapse - 1)).unwrap().is_some());
    assert_eq!(block_on(store.pairing(id(1), lapse)).unwrap(), None);
    assert!(
        block_on(store.open_requests(ACCOUNT, lapse))
            .unwrap()
            .is_empty()
    );
    let answer = Close::Answer(vec![0xAA; 398]);
    assert!(!block_on(store.close_request(id(1), ACCOUNT, member(0xD0), answer, lapse)).unwrap());
    // Its member may post again, and its place is free.
    let mut again = request(1, ACCOUNT, lapse);
    again.id = id(2);
    assert_eq!(open(&store, again, lapse), Opened::Opened);
}

pub fn a_request_closes_once_with_an_answer<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    let answer = vec![0xAB; 398];
    let close = |sealed: Vec<u8>| {
        block_on(store.close_request(id(1), ACCOUNT, member(0xD0), Close::Answer(sealed), NOW + 5))
            .unwrap()
    };
    assert!(close(answer.clone()));
    assert!(!close(vec![0xAC; 398]));
    assert!(
        !block_on(store.close_request(id(1), ACCOUNT, member(0xD0), Close::Decline, NOW + 6))
            .unwrap()
    );
    let held = block_on(backend.connect().pairing(id(1), NOW + 7))
        .unwrap()
        .expect("an answered request is kept until it lapses");
    assert_eq!(held.state, PairingState::Answered(answer));
    assert_eq!(held.member, member(1));
    assert_eq!(held.identity, ACCOUNT);
    assert_eq!((held.posted_at, held.until), (NOW, NOW + LIFE));
    assert!(!held.wait);
}

pub fn a_declined_request_keeps_no_sealed_bytes<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    let held = block_on(store.pairing(id(1), NOW)).unwrap().unwrap();
    assert_eq!(held.sealed, Some(vec![1; 317]));
    assert_eq!(held.state, PairingState::Open);
    assert!(
        block_on(store.close_request(id(1), ACCOUNT, member(0xD0), Close::Decline, NOW + 1))
            .unwrap()
    );
    let held = block_on(store.pairing(id(1), NOW + 2)).unwrap().unwrap();
    assert_eq!(held.state, PairingState::Declined);
    assert_eq!(held.sealed, None);
}

pub fn a_request_closes_only_for_its_identity<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    open(&store, wait(2, ACCOUNT, NOW), NOW);
    assert!(
        !block_on(store.close_request(id(1), OTHER, member(0xD0), Close::Decline, NOW)).unwrap()
    );
    // A wait is not a request: only `answer_wait` closes it.
    let answer = Close::Answer(vec![0xAA; 398]);
    assert!(!block_on(store.close_request(id(2), ACCOUNT, member(0xD0), answer, NOW)).unwrap());
    let state = |n| block_on(store.pairing(id(n), NOW)).unwrap().unwrap().state;
    assert_eq!(state(1), PairingState::Open);
    assert_eq!(state(2), PairingState::Open);
}

pub fn a_wait_is_answered_by_its_member_and_identity<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, wait(1, ACCOUNT, NOW), NOW);
    open(&store, request(2, ACCOUNT, NOW), NOW);
    let answer = |identity, n| {
        block_on(store.answer_wait(identity, member(n), vec![0xAB; 398], NOW + 1)).unwrap()
    };
    assert_eq!(answer(OTHER, 1), None);
    // A request is not a wait.
    assert_eq!(answer(ACCOUNT, 2), None);
    assert_eq!(answer(ACCOUNT, 1), Some(id(1)));
    assert_eq!(answer(ACCOUNT, 1), None);
    let held = block_on(store.pairing(id(1), NOW + 2)).unwrap().unwrap();
    assert!(held.wait);
    assert_eq!(held.sealed, None);
    assert_eq!(held.state, PairingState::Answered(vec![0xAB; 398]));
    assert_eq!(answer(ACCOUNT, 3), None);
}

pub fn open_requests_leave_out_waits_and_closed_ones<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(3, ACCOUNT, NOW + 2), NOW + 2);
    open(&store, request(1, ACCOUNT, NOW), NOW + 2);
    open(&store, wait(2, ACCOUNT, NOW + 1), NOW + 2);
    open(&store, request(4, ACCOUNT, NOW + 3), NOW + 3);
    open(&store, request(5, OTHER, NOW + 3), NOW + 3);
    block_on(store.close_request(id(4), ACCOUNT, member(0xD0), Close::Decline, NOW + 4)).unwrap();
    let open: Vec<_> = block_on(store.open_requests(ACCOUNT, NOW + 5))
        .unwrap()
        .into_iter()
        .map(|pairing| (pairing.id, pairing.sealed))
        .collect();
    assert_eq!(
        open,
        [(id(1), Some(vec![1; 317])), (id(3), Some(vec![3; 317]))]
    );
}

pub fn a_pairing_is_withdrawn_only_by_its_member_while_open<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    open(&store, wait(2, ACCOUNT, NOW), NOW);
    open(&store, request(3, ACCOUNT, NOW), NOW);
    assert_eq!(
        block_on(store.withdraw(id(1), member(2), NOW)).unwrap(),
        None
    );
    let withdrawn = block_on(store.withdraw(id(1), member(1), NOW)).unwrap();
    assert_eq!(withdrawn.map(|p| (p.id, p.wait)), Some((id(1), false)));
    assert_eq!(block_on(store.pairing(id(1), NOW)).unwrap(), None);
    let withdrawn = block_on(store.withdraw(id(2), member(2), NOW)).unwrap();
    assert_eq!(withdrawn.map(|p| (p.id, p.wait)), Some((id(2), true)));
    // An answered one is no longer open.
    let answer = Close::Answer(vec![0xAA; 398]);
    block_on(store.close_request(id(3), ACCOUNT, member(0xD0), answer, NOW)).unwrap();
    assert_eq!(
        block_on(store.withdraw(id(3), member(3), NOW)).unwrap(),
        None
    );
    assert!(block_on(store.pairing(id(3), NOW)).unwrap().is_some());
}

pub fn a_sweep_deletes_what_lapsed<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    open(&store, wait(2, OTHER, NOW + 1), NOW + 1);
    open(&store, request(3, ACCOUNT, NOW + 2), NOW + 2);
    let answer = Close::Answer(vec![0xAA; 398]);
    block_on(store.close_request(id(3), ACCOUNT, member(0xD0), answer, NOW + 3)).unwrap();
    open(&store, request(4, ACCOUNT, NOW + 10), NOW + 10);
    assert!(
        block_on(store.sweep_pairings(NOW + LIFE - 1))
            .unwrap()
            .is_empty()
    );
    let mut lapsed: Vec<_> = block_on(store.sweep_pairings(NOW + LIFE + 2))
        .unwrap()
        .into_iter()
        .map(|l| (l.id, l.identity, l.wait, l.open))
        .collect();
    lapsed.sort();
    assert_eq!(
        lapsed,
        [
            (id(1), ACCOUNT, false, true),
            (id(2), OTHER, true, true),
            (id(3), ACCOUNT, false, false),
        ]
    );
    // Gone, also when read at an earlier time.
    assert_eq!(block_on(store.pairing(id(3), NOW + 4)).unwrap(), None);
    assert!(block_on(store.pairing(id(4), NOW + 11)).unwrap().is_some());
    assert!(
        block_on(store.sweep_pairings(NOW + LIFE + 2))
            .unwrap()
            .is_empty()
    );
}

pub fn a_mailbox_sweep_deletes_what_lapsed_in_that_mailbox_only<B: Backend>(backend: &B)
where
    B::Store: PairingStore,
{
    let store = backend.connect();
    open(&store, request(1, ACCOUNT, NOW), NOW);
    open(&store, wait(2, OTHER, NOW + 1), NOW + 1);
    open(&store, request(3, ACCOUNT, NOW + 2), NOW + 2);
    let answer = Close::Answer(vec![0xAA; 398]);
    block_on(store.close_request(id(3), ACCOUNT, member(0xD0), answer, NOW + 3)).unwrap();
    open(&store, request(4, ACCOUNT, NOW + 10), NOW + 10);
    assert!(
        block_on(store.sweep_mailbox(ACCOUNT, NOW + LIFE - 1))
            .unwrap()
            .is_empty()
    );
    let mut lapsed: Vec<_> = block_on(store.sweep_mailbox(ACCOUNT, NOW + LIFE + 2))
        .unwrap()
        .into_iter()
        .map(|l| (l.id, l.identity, l.wait, l.open))
        .collect();
    lapsed.sort();
    assert_eq!(
        lapsed,
        [
            (id(1), ACCOUNT, false, true),
            (id(3), ACCOUNT, false, false)
        ]
    );
    // Gone, also when read at an earlier time; the other mailbox's wait
    // and the request that has not lapsed stay.
    assert_eq!(block_on(store.pairing(id(1), NOW + 4)).unwrap(), None);
    assert_eq!(block_on(store.pairing(id(3), NOW + 4)).unwrap(), None);
    assert!(block_on(store.pairing(id(2), NOW + 4)).unwrap().is_some());
    assert!(block_on(store.pairing(id(4), NOW + 11)).unwrap().is_some());
    // The lapsed request's member may post again at once.
    let mut again = request(1, ACCOUNT, NOW + LIFE + 3);
    again.id = id(5);
    assert_eq!(open(&store, again, NOW + LIFE + 3), Opened::Opened);
    assert!(
        block_on(store.sweep_mailbox(ACCOUNT, NOW + LIFE + 3))
            .unwrap()
            .is_empty()
    );
}
