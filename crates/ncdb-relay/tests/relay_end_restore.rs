//! RFC 0007, "Restores and the relay epoch" (NOC-890): a restore ends with
//! the relay re-applying every accepted shred in the restored log, so no
//! person-key record survives that such a shred deleted, and then drawing
//! a new epoch. A run may stop after any space and continue from there; it
//! draws the epoch only once every space is checked.
//!
//! A restored table can hold the record of a key whose shred the restored
//! log accepted, for example when the tables come back from slightly
//! different points in time. The tests make that state by writing the
//! record into the store directly, past the relay's checks.

mod support;

use std::cell::Cell;

use ed25519_dalek::SigningKey;
use ncdb_core::change::Change;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::{self, Role};
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{PersonKeyId, PersonKeyPut, PersonKeyRecord, PutOutcome, RelayStore};
use ncdb_relay::{EndRestore, Pushed, Relay};
use support::space::{Space, account, id, key, other_account, person, wrapped};
use support::{push, push_one, relay};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;
/// An admin of a second account, who signs off shreds.
const SECOND: u8 = 3;

/// A space on the relay with the creator, a second account's admin and a
/// writer who created the keys of persons 1 and 2, both records stored.
/// With `one_account`, the second admin is left out, so a shred signed off
/// by the writer's own account is provisional (RFC 0008).
fn held(relay: &Relay<SqliteStore>, creator: u8, one_account: bool) -> (Space, Change) {
    let mut space = Space::new(creator);
    let genesis = space.genesis.clone();
    let writer = space.add(creator, WRITER, Role::Writer, &[&genesis]);
    let mut changes = vec![genesis, writer];
    if !one_account {
        space.certify_by(SECOND, other_account(1));
        let second = space.add(creator, SECOND, Role::Admin, &[&changes[1]]);
        changes.push(second);
    }
    let one = space.person_key(WRITER, 1, 0xc1, &[changes.last().unwrap()]);
    let two = space.person_key(WRITER, 2, 0xc2, &[&one]);
    changes.extend([one, two.clone()]);
    let refs: Vec<&Change> = changes.iter().collect();
    let pushed = push(relay, creator, space.space, &refs);
    assert!(pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))));
    let records = vec![record(&space, 1), record(&space, 2)];
    block_on(relay.put_person_keys(id(WRITER), space.space, records)).expect("both are stored");
    (space, two)
}

fn record(space: &Space, who: u8) -> PersonKeyRecord {
    let generation = space.first_generation;
    let wrapped = wrapped(who, generation);
    let signature =
        membership::sign_record(&key(WRITER), space.space, person(who), generation, &wrapped);
    PersonKeyRecord {
        id: PersonKeyId(person(who)),
        generation,
        writer: id(WRITER),
        wrapped,
        signature: signature.to_vec(),
    }
}

/// The writer shreds person 1's key, signed off by `sign_off`, and the
/// relay accepts it.
fn shred(relay: &Relay<SqliteStore>, space: &mut Space, last: &Change, sign_off: SigningKey) {
    let shred = space.shred(WRITER, 1, &sign_off, &[last]);
    assert!(matches!(
        push_one(relay, WRITER, &shred),
        Pushed::Accepted(_)
    ));
}

/// The restored table holds person 1's record again, as it was before the
/// shred deleted it.
fn restored(relay: &Relay<SqliteStore>, space: &Space) {
    let put = PersonKeyPut {
        record: record(space, 1),
        replaces: None,
    };
    let outcome = block_on(relay.store().put_person_keys(space.space, vec![put]));
    assert_eq!(outcome.expect("the store takes it"), PutOutcome::Stored);
}

/// The person-key ids whose records the store keeps.
fn stored(relay: &Relay<SqliteStore>, space: SpaceId) -> Vec<[u8; 16]> {
    block_on(relay.store().person_keys(space))
        .expect("the store reads")
        .into_iter()
        .map(|r| r.id.0)
        .collect()
}

#[test]
fn a_restore_deletes_the_record_of_a_key_an_accepted_shred_destroyed() {
    let (relay, _dir) = relay();
    let (mut space, last) = held(&relay, CREATOR, false);
    shred(&relay, &mut space, &last, other_account(1));
    restored(&relay, &space);
    assert_eq!(stored(&relay, space.space), [person(1), person(2)]);

    let ended = block_on(relay.end_restore(None, || true)).expect("the restore ends");

    assert!(
        matches!(
            ended,
            EndRestore::Done {
                spaces: 1,
                deleted: 1,
                ..
            }
        ),
        "{ended:?}"
    );
    assert_eq!(stored(&relay, space.space), [person(2)]);
}

#[test]
fn a_restore_ends_with_a_new_epoch_and_keeps_records_no_shred_destroyed() {
    let (relay, _dir) = relay();
    let (space, _) = held(&relay, CREATOR, false);
    let before = block_on(relay.store().epoch()).unwrap();

    let ended = block_on(relay.end_restore(None, || true)).expect("the restore ends");

    let EndRestore::Done {
        epoch,
        spaces,
        deleted,
    } = ended
    else {
        panic!("one run checks one space: {ended:?}");
    };
    assert_ne!(epoch, before, "a restore draws a new epoch");
    assert_eq!(block_on(relay.store().epoch()).unwrap(), epoch);
    assert_eq!((spaces, deleted), (1, 0));
    assert_eq!(stored(&relay, space.space), [person(1), person(2)]);
}

/// A provisional shred keeps its record until an accepted finalize (RFC
/// 0008, "A shred is final when accepted"), through a restore too.
#[test]
fn a_restore_keeps_the_record_of_a_provisional_shred() {
    let (relay, _dir) = relay();
    let (mut space, last) = held(&relay, CREATOR, true);
    shred(&relay, &mut space, &last, account());
    assert_eq!(stored(&relay, space.space), [person(1), person(2)]);

    let ended = block_on(relay.end_restore(None, || true)).expect("the restore ends");

    assert!(
        matches!(ended, EndRestore::Done { deleted: 0, .. }),
        "{ended:?}"
    );
    assert_eq!(stored(&relay, space.space), [person(1), person(2)]);
}

/// A run that must stop does so after a space, draws no epoch and names
/// the space it stopped after; the next run continues after it, and ends.
#[test]
fn a_restore_stopped_after_a_space_continues_there_and_draws_the_epoch_once() {
    let (relay, _dir) = relay();
    let mut spaces = Vec::new();
    for creator in [CREATOR, 4] {
        let (mut space, last) = held(&relay, creator, false);
        shred(&relay, &mut space, &last, other_account(1));
        restored(&relay, &space);
        spaces.push(space.space);
    }
    spaces.sort();
    let before = block_on(relay.store().epoch()).unwrap();
    let asked = Cell::new(0);

    let first = block_on(relay.end_restore(None, || {
        asked.set(asked.get() + 1);
        false
    }))
    .expect("the run stops");

    assert_eq!(
        first,
        EndRestore::Paused {
            after: spaces[0],
            spaces: 1,
            deleted: 1,
        }
    );
    assert_eq!(asked.get(), 1, "it asks once, after the first space");
    assert_eq!(block_on(relay.store().epoch()).unwrap(), before);
    assert_eq!(stored(&relay, spaces[0]), [person(2)]);
    assert_eq!(stored(&relay, spaces[1]), [person(1), person(2)]);

    let second = block_on(relay.end_restore(Some(spaces[0]), || false)).expect("the restore ends");

    let EndRestore::Done {
        epoch,
        spaces: checked,
        deleted,
    } = second
    else {
        panic!("the last space ends the restore: {second:?}");
    };
    assert_ne!(epoch, before);
    assert_eq!((checked, deleted), (1, 1));
    assert_eq!(stored(&relay, spaces[1]), [person(2)]);
}
