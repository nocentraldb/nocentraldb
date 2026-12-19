//! RFC 0007, "Restores and the relay epoch" (NOC-890), on the AWS
//! backend: ending a restore deletes the person-key record of a key that
//! an accepted shred in the restored log destroyed, keeps the others, and
//! draws a new epoch into the reserved item. Against the AWS Emulator,
//! ignored unless one runs on this machine (docs/aws-emulator.md).

#[path = "backend/fresh.rs"]
mod fresh;
#[path = "../../ncdb-core/tests/support/space.rs"]
#[allow(dead_code)]
mod space;

use std::collections::BTreeSet;

use fresh::fresh;
use ncdb_core::change::Change;
use ncdb_core::membership::{self, Role};
use ncdb_relay::conformance::{Backend, block_on};
use ncdb_relay::store::{PersonKeyId, PersonKeyPut, PersonKeyRecord, PutOutcome, RelayStore};
use ncdb_relay::{Config, EndRestore, Pushed, Relay};
use space::{Space, account, id, key, other_account, person, wrapped};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;
/// An admin of a second account, who signs off the shred.
const SECOND: u8 = 3;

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

#[test]
#[ignore = "needs the AWS Emulator on this machine, with telemetry off: see docs/aws-emulator.md"]
fn ending_a_restore_deletes_a_shredded_record_and_draws_a_new_epoch() {
    let aws = fresh();
    let mut config = Config::new(BTreeSet::from([account().verifying_key().to_bytes()]));
    config.clock = || 1_700_000_000_000;
    let relay = Relay::new(aws.connect(), config);

    let mut space = Space::new(CREATOR);
    let genesis = space.genesis.clone();
    let writer = space.add(CREATOR, WRITER, Role::Writer, &[&genesis]);
    space.certify_by(SECOND, other_account(1));
    let second = space.add(CREATOR, SECOND, Role::Admin, &[&writer]);
    let one = space.person_key(WRITER, 1, 0xc1, &[&second]);
    let two = space.person_key(WRITER, 2, 0xc2, &[&one]);
    let changes: Vec<&Change> = vec![&genesis, &writer, &second, &one, &two];
    let frames = changes.iter().map(|c| c.bytes().to_vec()).collect();
    let pushed = block_on(relay.push(id(CREATOR), space.space, frames)).results;
    assert!(pushed.iter().all(|p| matches!(p, Pushed::Accepted(_))));
    let records = vec![record(&space, 1), record(&space, 2)];
    block_on(relay.put_person_keys(id(WRITER), space.space, records)).expect("both are stored");
    let shred = space.shred(WRITER, 1, &other_account(1), &[&two]);
    let pushed = block_on(relay.push(id(WRITER), space.space, vec![shred.bytes().to_vec()]));
    assert!(matches!(pushed.results[..], [Pushed::Accepted(_)]));

    // The restored table holds person 1's record again.
    let put = PersonKeyPut {
        record: record(&space, 1),
        replaces: None,
    };
    let outcome = block_on(relay.store().put_person_keys(space.space, vec![put])).unwrap();
    assert_eq!(outcome, PutOutcome::Stored);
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
    assert_eq!((spaces, deleted), (1, 1));
    assert_ne!(epoch, before);
    assert_eq!(block_on(aws.connect().epoch()).unwrap(), epoch);
    let stored: Vec<_> = block_on(aws.connect().person_keys(space.space))
        .unwrap()
        .into_iter()
        .map(|r| r.id.0)
        .collect();
    assert_eq!(stored, [person(2)]);
}
