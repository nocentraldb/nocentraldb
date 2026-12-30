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

/// A write is committed whole or not at all (NOC-1080): when its content
/// is not stored, the person-key entry folded before it is not kept
/// either, and neither is its key or its record.
#[test]
fn a_write_whose_content_is_not_stored_keeps_neither_its_person_key_nor_its_record() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let space = now(db.spaces().create()).unwrap();
    let id = space.id().0;
    let held = db.lock().view.log(id).unwrap().len() as u64;
    // The person-key entry is folded; the content after it is not.
    fail_stores_from(&dir.0.join("data"), id, held + 1);

    let written = now(space.create("projects", [("name", Value::from("Anna"))]));

    assert!(written.is_err());
    let inner = db.lock();
    assert!(as_the_log_holds(&inner, id));
    assert_eq!(
        inner.view.log(id).unwrap().len() as u64,
        held,
        "no entry is kept"
    );
    assert!(inner.spaces[&id].person_keys.is_empty(), "no key is held");
    assert!(
        inner.view.person_key_records(id).unwrap().is_empty(),
        "no record is kept"
    );
    let waiting = inner.view.waiting_person_key_records().unwrap();
    assert!(
        waiting.iter().all(|(space, _)| *space != id),
        "no record waits to be put"
    );
}

/// A write whose commit fails answers that error (NOC-1080): nothing of
/// it is in the log or in memory, no watcher hears of it, and the next
/// write goes through.
#[test]
fn a_write_whose_commit_fails_answers_its_error_and_keeps_nothing() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let space = now(db.spaces().create()).unwrap();
    let id = space.id().0;
    let feed = db.folds();
    let held = db.lock().view.log(id).unwrap().len();

    crate::elsewhere::hook::fail_next_commit();
    let written = now(space.create("projects", [("name", Value::from("Anna"))]));

    assert_eq!(
        written.unwrap_err().code(),
        crate::ErrorCode::StorageFailed,
        "the commit's error is the answer"
    );
    {
        let inner = db.lock();
        assert_eq!(
            inner.view.log(id).unwrap().len(),
            held,
            "the log keeps nothing"
        );
        assert!(as_the_log_holds(&inner, id));
        assert!(inner.spaces[&id].person_keys.is_empty(), "no key is held");
        assert!(inner.view.person_key_records(id).unwrap().is_empty());
    }
    assert!(feed.take().is_empty(), "no watcher hears of it");

    let written = now(space.create("projects", [("name", Value::from("Ben"))])).unwrap();
    assert!(
        now(space.get("projects", written.ids[0]))
            .unwrap()
            .is_some()
    );
    // The person key's entry, then the content.
    assert_eq!(db.lock().view.log(id).unwrap().len(), held + 2);
    assert_eq!(feed.take().len(), 1, "the watchers hear of the next write");
    assert!(space.status().current().equivocations.is_empty());
}

/// A write that cannot take the write lock, because another connection
/// holds it past SQLite's busy timeout, answers an error and keeps
/// nothing; once the lock is free, the next write goes through
/// (NOC-1080).
#[test]
fn a_write_that_does_not_get_the_write_lock_answers_an_error_and_keeps_nothing() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let space = now(db.spaces().create()).unwrap();
    let id = space.id().0;
    let held = db.lock().view.log(id).unwrap().len();
    let other =
        rusqlite::Connection::open(dir.0.join("data").join(crate::db::DATABASE_FILE)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();

    let written = now(space.create("projects", [("name", Value::from("Anna"))]));

    assert_eq!(written.unwrap_err().code(), crate::ErrorCode::StorageFailed);
    other.execute_batch("ROLLBACK").unwrap();
    {
        let inner = db.lock();
        assert_eq!(inner.view.log(id).unwrap().len(), held);
        assert!(as_the_log_holds(&inner, id));
    }
    now(space.create("projects", [("name", Value::from("Ben"))])).unwrap();
    assert_eq!(db.lock().view.log(id).unwrap().len(), held + 2);
}

/// A read is neither held up nor refused while another connection holds
/// the write lock with a write it has not committed (NOC-1080): in WAL
/// mode, a reader waits for no writer.
#[test]
fn a_read_is_not_held_up_by_another_connections_open_write() {
    let dir = TempDir::new();
    let db = open_at(&dir);
    let space = now(db.spaces().create()).unwrap();
    let written = now(space.create("projects", [("name", Value::from("Anna"))])).unwrap();
    let other =
        rusqlite::Connection::open(dir.0.join("data").join(crate::db::DATABASE_FILE)).unwrap();
    other
        .execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE beside (x); INSERT INTO beside VALUES (1);",
        )
        .unwrap();

    let start = std::time::Instant::now();
    let read = now(space.get("projects", written.ids[0])).unwrap();
    let report = space.status().current();
    let spaces = now(db.spaces().get(space.id()));
    let took = start.elapsed();

    other.execute_batch("ROLLBACK").unwrap();
    assert!(read.is_some());
    assert!(report.equivocations.is_empty());
    assert!(spaces.is_ok());
    assert!(
        took < std::time::Duration::from_secs(1),
        "the reads took {took:?}"
    );
}
