//! Writes that are not stored (NOC-813): when SQLite fails while a write
//! stores a person key or a new space's control changes, nothing of them
//! is kept, and the space's state in memory is what the log holds. The
//! helpers make a store fail in SQLite and compare the state in memory
//! with the log, for these tests and the sync's.

use std::path::Path;

use ncdb_core::ids::SpaceId;

use crate::db::{Inner, SpaceState};
use crate::keys::{Keys, Secrets};
use crate::sync::tests::support::{TempDir, account, now};
use crate::{Db, OpenOptions, Value};

/// Makes every store into the log of the database in `dir` fail in SQLite
/// from now on, through a connection of its own.
pub(crate) fn fail_stores(dir: &Path) {
    let conn = rusqlite::Connection::open(dir.join(crate::db::DATABASE_FILE)).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_store BEFORE INSERT ON log
         BEGIN SELECT RAISE(ABORT, 'a store that fails'); END;",
    )
    .unwrap();
}

/// Makes every store into the log of the database in `dir` fail in SQLite
/// from now on when the log holds a change of the same space already, so
/// a new space's genesis is stored and what follows it is not.
fn fail_stores_after_a_genesis(dir: &Path) {
    let conn = rusqlite::Connection::open(dir.join(crate::db::DATABASE_FILE)).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_store BEFORE INSERT ON log
         WHEN EXISTS (SELECT 1 FROM log WHERE space_id = NEW.space_id)
         BEGIN SELECT RAISE(ABORT, 'a store that fails'); END;",
    )
    .unwrap();
}

/// Makes every store into the log of `space` in the database in `dir`
/// fail in SQLite from now on once the log holds `held` changes of it, so
/// the next `held` minus what it holds now are stored and the rest fail.
fn fail_stores_from(dir: &Path, space: SpaceId, held: u64) {
    let conn = rusqlite::Connection::open(dir.join(crate::db::DATABASE_FILE)).unwrap();
    let space: String = space.0.iter().map(|byte| format!("{byte:02x}")).collect();
    conn.execute_batch(&format!(
        "CREATE TRIGGER fail_store BEFORE INSERT ON log
         WHEN (SELECT count(*) FROM log WHERE space_id = X'{space}') >= {held}
         BEGIN SELECT RAISE(ABORT, 'a store that fails'); END;"
    ))
    .unwrap();
}

/// Whether the checks of `space` in memory resolve as its log does.
pub(crate) fn as_the_log_holds(inner: &Inner, space: SpaceId) -> bool {
    let read_again = SpaceState::from_log(&inner.view, space, inner.member.key());
    inner.spaces[&space].checks.resolved() == read_again.checks.resolved()
}

/// A database on the personal test model in `dir`, without a relay.
fn open_at(dir: &TempDir) -> Db {
    let key_file = dir.0.join("member.key");
    let keys = Keys::of_account(Secrets::new([1; 32], [0x81; 32]), account());
    std::fs::write(&key_file, keys.encode()).unwrap();
    let options = OpenOptions::new(&crate::personal_write_tests::lock())
        .path(dir.0.join("data"))
        .key_file(key_file);
    now(Db::open(options)).expect("the personal lock opens")
}

#[test]
fn a_write_whose_person_key_is_not_stored_leaves_the_space_as_the_log_holds_it() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let space = now(db.spaces().create()).unwrap();
    fail_stores(&dir.0.join("data"));

    let written = now(space.create("projects", [("name", Value::from("Anna"))]));

    assert!(written.is_err());
    let inner = db.lock();
    assert!(as_the_log_holds(&inner, space.id().0));
    assert!(inner.spaces[&space.id().0].person_keys.is_empty());
}

#[test]
fn a_space_whose_creation_is_not_stored_is_kept_nowhere() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let before: Vec<SpaceId> = db.lock().view.spaces().collect();
    fail_stores_after_a_genesis(&dir.0.join("data"));

    assert!(now(db.spaces().create()).is_err());

    let inner = db.lock();
    assert_eq!(inner.view.spaces().collect::<Vec<_>>(), before);
    assert!(inner.spaces.keys().all(|space| before.contains(space)));
}

#[test]
fn a_person_key_that_is_stored_keeps_its_record_whatever_happens_to_the_write_after_it() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let space = now(db.spaces().create()).unwrap();
    let id = space.id().0;
    let held = db.lock().view.log(id).unwrap().len() as u64;
    // The person-key entry is stored; the content after it is not.
    fail_stores_from(&dir.0.join("data"), id, held + 1);

    let written = now(space.create("projects", [("name", Value::from("Anna"))]));

    assert!(written.is_err());
    let inner = db.lock();
    let keys: Vec<[u8; 16]> = inner.spaces[&id].person_keys.keys().copied().collect();
    assert_eq!(keys.len(), 1, "the stored entry's key is held");
    let kept: Vec<[u8; 16]> = inner
        .view
        .person_key_records(id)
        .unwrap()
        .iter()
        .map(|record| record.person_key)
        .collect();
    assert_eq!(kept, keys, "its record is kept");
    let waiting = inner.view.waiting_person_key_records().unwrap();
    let waiting: Vec<[u8; 16]> = waiting
        .iter()
        .filter(|(space, _)| *space == id)
        .map(|(_, record)| record.person_key)
        .collect();
    assert_eq!(waiting, keys, "its record waits to be put");
}
