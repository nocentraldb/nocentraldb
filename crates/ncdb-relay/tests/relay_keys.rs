//! RFC 0007, "Keys and the person-key store": `keys` answers a member's key
//! envelopes, the key chain and every other control change, in
//! pages after a position of one epoch. A page stops at the backend's
//! bound or before it outgrows one message, and names where it stopped in
//! `next`; a page may hold no entry (NOC-658).

mod support;

use ncdb_core::change::Change;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::Role;
use ncdb_relay::conformance::block_on;
use ncdb_relay::page::Downloads;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{Entry, Epoch, RelayStore};
use ncdb_relay::wire::{self, Carried, Item, MAX_MESSAGE};
use ncdb_relay::{ErrorCode, Keys, Pushed, Relay};
use support::space::{Space, id};
use support::{TempDir, push, relay};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;
const READER: u8 = 2;

/// Download URLs that name the entry's position.
struct Urls;

impl Downloads for Urls {
    async fn url(&self, _: SpaceId, entry: &Entry) -> Result<String, ErrorCode> {
        Ok(format!("https://frames.invalid/{}", entry.position))
    }
}

fn epoch(relay: &Relay<SqliteStore>) -> Epoch {
    block_on(relay.store().epoch()).expect("the epoch")
}

fn keys(
    relay: &Relay<SqliteStore>,
    reader: u8,
    space: SpaceId,
    after: u64,
    span: u64,
) -> Result<Keys, ErrorCode> {
    let epoch = epoch(relay);
    block_on(relay.keys(&Urls, id(reader), space, epoch, after, span))
}

fn positions(items: &[Item]) -> Vec<u64> {
    items.iter().map(|item| item.position).collect()
}

/// The frames of `items`, which all come inline.
fn frames(items: &[Item]) -> Vec<Vec<u8>> {
    items
        .iter()
        .map(|item| match &item.carried {
            Carried::Frame(frame) => frame.clone(),
            Carried::Download { .. } => panic!("a download"),
        })
        .collect()
}

fn accepted(relay: &Relay<SqliteStore>, uploader: u8, space: SpaceId, changes: &[&Change]) {
    for result in push(relay, uploader, space, changes) {
        assert!(matches!(result, Pushed::Accepted(_)), "{result:?}");
    }
}

/// A space whose log holds, at positions 1 to 10: the genesis, the adds
/// of a writer and a reader, a sealed change, an envelope to each, a
/// person-key entry, a key chain entry, the reader's removal and another
/// sealed change.
fn space() -> (Relay<SqliteStore>, TempDir, Space, Vec<Change>) {
    let (relay, dir) = relay();
    let mut space = Space::new(CREATOR);
    let genesis = space.genesis.clone();
    let writer = space.add(CREATOR, WRITER, Role::Writer, &[&genesis]);
    let reader = space.add(CREATOR, READER, Role::Reader, &[&writer]);
    let sealed = space.sealed(CREATOR, Vec::new());
    let to_writer = space.envelope(CREATOR, WRITER, &[&reader]);
    let to_reader = space.envelope(CREATOR, READER, &[&to_writer]);
    let person = space.person_key(WRITER, 1, 0xc1, &[&to_reader]);
    let (chain, _) = space.rotate(CREATOR, &[space.first_generation], &[&person]);
    let removal = space.remove(CREATOR, READER, 0, &[&chain]);
    let later = space.sealed(CREATOR, Vec::new());
    let log = vec![
        genesis, writer, reader, sealed, to_writer, to_reader, person, chain, removal, later,
    ];
    accepted(
        &relay,
        CREATOR,
        space.space,
        &log.iter().collect::<Vec<_>>(),
    );
    (relay, dir, space, log)
}

#[test]
fn keys_returns_the_own_envelopes_the_chain_and_every_other_control_change() {
    let (relay, _dir, space, log) = space();
    let keys = keys(&relay, WRITER, space.space, 0, u64::MAX).expect("the writer reads");
    assert_eq!(positions(&keys.envelopes), [5]);
    assert_eq!(positions(&keys.chain), [8]);
    // The envelope to the reader and the person-key entry are in the
    // causal past of the changes after them.
    assert_eq!(positions(&keys.controls), [1, 2, 3, 6, 7, 9]);
    assert_eq!(keys.next, None);
    assert_eq!(frames(&keys.controls)[0], log[0].bytes());
    assert_eq!(frames(&keys.envelopes)[0], log[4].bytes());
    assert!(keys.controls.iter().all(|item| item.accepted_at > 0));
}

#[test]
fn keys_starts_after_the_position_it_is_given() {
    let (relay, _dir, space, _) = space();
    let keys = keys(&relay, WRITER, space.space, 5, u64::MAX).expect("the writer reads");
    assert!(keys.envelopes.is_empty());
    assert_eq!(positions(&keys.chain), [8]);
    assert_eq!(positions(&keys.controls), [6, 7, 9]);
    assert_eq!(keys.next, None);
}

#[test]
fn an_answer_stops_at_the_backend_s_bound_and_names_where_it_stopped() {
    let (relay, _dir, space, _) = space();
    let first = keys(&relay, WRITER, space.space, 0, 3).expect("a first page");
    assert_eq!(positions(&first.controls), [1, 2, 3]);
    assert_eq!(first.next, Some(3));
    let second = keys(&relay, WRITER, space.space, 3, 3).expect("a second page");
    assert_eq!(positions(&second.envelopes), [5]);
    assert_eq!(positions(&second.controls), [6]);
    assert!(second.chain.is_empty());
    assert_eq!(second.next, Some(6));
    let third = keys(&relay, WRITER, space.space, 6, 3).expect("a third page");
    assert_eq!(positions(&third.chain), [8]);
    assert_eq!(positions(&third.controls), [7, 9]);
    assert_eq!(third.next, Some(9));
    let last = keys(&relay, WRITER, space.space, 9, 3).expect("the last page");
    assert_eq!(last, Keys::default());
}

#[test]
fn an_answer_may_hold_no_entry() {
    let (relay, _dir, mut space, log) = space();
    let sealed: Vec<Change> = (0..5).map(|_| space.sealed(CREATOR, Vec::new())).collect();
    accepted(
        &relay,
        CREATOR,
        space.space,
        &sealed.iter().collect::<Vec<_>>(),
    );
    let empty = keys(&relay, WRITER, space.space, log.len() as u64, 3).expect("a page");
    assert_eq!(
        empty,
        Keys {
            next: Some(13),
            ..Keys::default()
        }
    );
}

#[test]
fn a_space_with_many_members_comes_in_pages_that_each_fit_one_message() {
    let (relay, _dir) = relay();
    let mut space = Space::new(CREATOR);
    let mut log = vec![space.genesis.clone()];
    for member in 10..=200u8 {
        let previous = log.last().expect("a change").clone();
        log.push(space.add(CREATOR, member, Role::Reader, &[&previous]));
    }
    accepted(
        &relay,
        CREATOR,
        space.space,
        &log.iter().collect::<Vec<_>>(),
    );
    let (mut after, mut members, mut pages) = (0, Vec::new(), 0);
    loop {
        let keys = keys(&relay, 10, space.space, after, u64::MAX).expect("a page");
        assert!(wire::keys(u64::MAX, space.space, &keys).len() <= MAX_MESSAGE);
        members.extend(frames(&keys.controls));
        pages += 1;
        match keys.next {
            Some(next) => after = next,
            None => break,
        }
    }
    assert!(pages > 1, "{pages} pages");
    let expected: Vec<Vec<u8>> = log.iter().map(|c| c.bytes().to_vec()).collect();
    assert_eq!(members, expected);
}

#[test]
fn keys_on_another_epoch_is_refused_with_epoch_changed() {
    let (relay, _dir, space, _) = space();
    let other = Epoch([0xee; 16]);
    let refused = block_on(relay.keys(&Urls, id(WRITER), space.space, other, 0, u64::MAX));
    assert_eq!(refused, Err(ErrorCode::EpochChanged));
}

#[test]
fn keys_after_the_head_is_a_bad_cursor() {
    let (relay, _dir, space, log) = space();
    let after = log.len() as u64 + 1;
    let refused = keys(&relay, WRITER, space.space, after, u64::MAX);
    assert_eq!(refused, Err(ErrorCode::BadCursor));
}

#[test]
fn only_current_members_read_keys() {
    let (relay, _dir, space, _) = space();
    assert_eq!(
        keys(&relay, 9, space.space, 0, u64::MAX),
        Err(ErrorCode::NotMember)
    );
    assert_eq!(
        keys(&relay, WRITER, SpaceId([7; 16]), 0, u64::MAX),
        Err(ErrorCode::UnknownSpace)
    );
}
