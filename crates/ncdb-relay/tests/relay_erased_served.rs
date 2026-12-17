//! The relay serves no record of an erased person key (RFC 0007, "Keys and
//! the person-key store"; RFC 0003, "The person key"; Carsten, 2026-12-13,
//! NOC-962): once a person's key is shredded, nobody may recognize that
//! person again, so while an accepted shred erases the key and no accepted
//! take-back restored it, `person-keys` leaves its record out for every
//! member. The relay keeps the record while the shred is provisional, and
//! serves it again after a take-back; a re-wrap written after the take-back
//! is stored and served under the new generation.

mod support;

use ncdb_core::change::Change;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::{self, Entry, ErasureDecision, Role};
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{PersonKeyId, PersonKeyRecord, RelayStore};
use ncdb_relay::{Pushed, Relay};
use support::space::{Space, account, id, key, person, wrapped};
use support::{push, push_one, relay};

/// The creator, an admin of the one account.
const CREATOR: u8 = 0;
/// A writer of the same account, who performs the erasure.
const WRITER: u8 = 1;
/// A reader of the same account, added after the shred.
const READER: u8 = 2;

/// A one-account space on the relay: the creator and a writer of its
/// account, who created persons 1 and 2's keys, whose records are stored.
fn held() -> (Relay<SqliteStore>, support::TempDir, Space, Vec<Change>) {
    let (relay, dir) = relay();
    let mut space = Space::new(CREATOR);
    let genesis = space.genesis.clone();
    let writer = space.add(CREATOR, WRITER, Role::Writer, &[&genesis]);
    let one = space.person_key(WRITER, 1, 0xc1, &[&writer]);
    let two = space.person_key(WRITER, 2, 0xc2, &[&one]);
    let held = vec![genesis, writer, one, two];
    let refs: Vec<&Change> = held.iter().collect();
    let pushed = push(&relay, CREATOR, space.space, &refs);
    assert!(pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))));
    let first = space.first_generation;
    let records = vec![record(space.space, 1, first), record(space.space, 2, first)];
    block_on(relay.put_person_keys(id(WRITER), space.space, records)).expect("it is stored");
    (relay, dir, space, held)
}

/// The record of simulated person `who` under `generation`, by the writer.
fn record(space: SpaceId, who: u8, generation: u64) -> PersonKeyRecord {
    let wrapped = wrapped(who, generation);
    let signature = membership::sign_record(&key(WRITER), space, person(who), generation, &wrapped);
    PersonKeyRecord {
        id: PersonKeyId(person(who)),
        generation,
        writer: id(WRITER),
        wrapped,
        signature: signature.to_vec(),
    }
}

/// The person-key ids and generations of the records `reader` is served.
fn served(relay: &Relay<SqliteStore>, reader: u8, space: SpaceId) -> Vec<([u8; 16], u64)> {
    block_on(relay.person_keys(id(reader), space))
        .expect("the member reads the records")
        .into_iter()
        .map(|r| (r.id.0, r.generation))
        .collect()
}

/// The person-key ids of the records the store keeps.
fn kept(relay: &Relay<SqliteStore>, space: SpaceId) -> Vec<[u8; 16]> {
    block_on(relay.store().person_keys(space))
        .expect("the store reads the records")
        .into_iter()
        .map(|r| r.id.0)
        .collect()
}

fn accepted(relay: &Relay<SqliteStore>, uploader: u8, change: &Change) {
    let pushed = push_one(relay, uploader, change);
    assert!(matches!(pushed, Pushed::Accepted(_)), "{pushed:?}");
}

fn decide(space: &mut Space, shred: &Change, finalize: bool, deps: &[&Change]) -> Change {
    let entry = Entry::ErasureDecision(ErasureDecision {
        shred: shred.id(),
        finalize,
    });
    space.write(CREATOR, entry, deps)
}

#[test]
fn no_member_is_served_the_record_of_a_provisionally_erased_key() {
    let (relay, _dir, mut space, held) = held();
    let shred = space.shred(WRITER, 1, &account(), &[&held[3]]);
    accepted(&relay, WRITER, &shred);
    let reader = space.add(CREATOR, READER, Role::Reader, &[&shred]);
    accepted(&relay, CREATOR, &reader);

    let first = space.first_generation;
    for member in [CREATOR, WRITER, READER] {
        assert_eq!(served(&relay, member, space.space), [(person(2), first)]);
    }
    assert_eq!(kept(&relay, space.space), [person(1), person(2)], "kept");
}

#[test]
fn after_a_take_back_the_record_is_served_again() {
    let (relay, _dir, mut space, held) = held();
    let shred = space.shred(WRITER, 1, &account(), &[&held[3]]);
    accepted(&relay, WRITER, &shred);
    let reader = space.add(CREATOR, READER, Role::Reader, &[&shred]);
    accepted(&relay, CREATOR, &reader);

    let take_back = decide(&mut space, &shred, false, &[&reader]);
    accepted(&relay, CREATOR, &take_back);

    let first = space.first_generation;
    let mut got = served(&relay, READER, space.space);
    got.sort();
    assert_eq!(got, [(person(1), first), (person(2), first)]);
}

#[test]
fn a_re_wrap_after_a_take_back_is_stored_and_served() {
    let (relay, _dir, mut space, held) = held();
    let shred = space.shred(WRITER, 1, &account(), &[&held[3]]);
    accepted(&relay, WRITER, &shred);
    let take_back = decide(&mut space, &shred, false, &[&shred]);
    accepted(&relay, CREATOR, &take_back);
    let first = space.first_generation;
    let (chain, fresh) = space.rotate(CREATOR, &[first], &[&take_back]);
    accepted(&relay, CREATOR, &chain);
    let rewrap = space.person_key_at(WRITER, 1, 0xc1, fresh, &[&chain]);
    accepted(&relay, WRITER, &rewrap);

    let records = vec![record(space.space, 1, fresh)];
    block_on(relay.put_person_keys(id(WRITER), space.space, records)).expect("it is stored");

    assert!(served(&relay, CREATOR, space.space).contains(&(person(1), fresh)));
}
