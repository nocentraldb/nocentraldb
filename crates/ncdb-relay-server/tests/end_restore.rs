//! `ncdb-relay end-restore --database <path>` ends a restore of the
//! self-hosted relay (RFC 0007, "Restores and the relay epoch"; NOC-890,
//! names decided on NOC-1006): run while the server is stopped, it
//! re-applies every accepted shred in the restored database, then draws a
//! new epoch, and prints one line saying so.

mod support;

use std::collections::BTreeSet;
use std::process::{Command, Output};

use ncdb_core::change::Change;
use ncdb_core::membership::{self, Role};
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::{PersonKeyId, PersonKeyPut, PersonKeyRecord, PutOutcome, RelayStore};
use ncdb_relay::{Pushed, Relay};
use support::space::{Space, account, id, key, other_account, person, wrapped};
use support::{TempDir, hex};

const CREATOR: u8 = 0;
const WRITER: u8 = 1;
/// An admin of a second account, who signs off the shred.
const SECOND: u8 = 3;

fn end_restore(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ncdb-relay"))
        .arg("end-restore")
        .args(args)
        .output()
        .expect("ncdb-relay runs")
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

/// A database as a restore can leave it: a space whose log accepted the
/// shred of person 1's key, with person 1's record stored again, and
/// person 2's record. Returns the space and the database's epoch.
fn restored(dir: &TempDir) -> (Space, [u8; 16]) {
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let allowed = BTreeSet::from([account().verifying_key().to_bytes()]);
    let relay = Relay::new(store, ncdb_relay_server::config(allowed));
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
    let put = PersonKeyPut {
        record: record(&space, 1),
        replaces: None,
    };
    let outcome = block_on(relay.store().put_person_keys(space.space, vec![put])).unwrap();
    assert_eq!(outcome, PutOutcome::Stored);
    let epoch = block_on(relay.store().epoch()).unwrap().0;
    (space, epoch)
}

#[test]
fn end_restore_deletes_a_shredded_record_draws_a_new_epoch_and_says_so() {
    let dir = TempDir::new();
    let (space, before) = restored(&dir);

    let output = end_restore(&[
        std::ffi::OsStr::new("--database"),
        dir.database().as_os_str(),
    ]);

    assert!(output.status.success(), "{output:?}");
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let epoch = block_on(store.epoch()).unwrap().0;
    assert_ne!(epoch, before, "a restore ends with a new epoch");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "end-restore: done, epoch {}, 1 spaces checked, 1 person-key records deleted\n",
            hex(&epoch)
        )
    );
    let stored: Vec<_> = block_on(store.person_keys(space.space))
        .unwrap()
        .into_iter()
        .map(|r| r.id.0)
        .collect();
    assert_eq!(stored, [person(2)]);
}

/// A path with no database is refused, so a mistyped path does not end a
/// restore on a new, empty database.
#[test]
fn end_restore_refuses_a_path_without_a_database() {
    let dir = TempDir::new();

    let output = end_restore(&[
        std::ffi::OsStr::new("--database"),
        dir.database().as_os_str(),
    ]);

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!dir.database().exists(), "no database is created");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("ncdb-relay end-restore: "), "{stderr}");
}

#[test]
fn end_restore_takes_only_the_database() {
    let dir = TempDir::new();
    restored(&dir);
    let database = dir.database();
    let other = std::ffi::OsStr::new;

    for args in [
        vec![],
        vec![other("--database")],
        vec![
            other("--database"),
            database.as_os_str(),
            other("--listen"),
            other("127.0.0.1:0"),
        ],
    ] {
        let output = end_restore(&args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("ncdb-relay end-restore --database <path>"),
            "{stderr}"
        );
    }
}
