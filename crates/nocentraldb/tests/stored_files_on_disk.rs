//! Where a database's stored files lie on disk, and how processes share
//! them (RFC 0022, "On a member"; NOC-853): the store and its lock lie
//! beside the database file under the directory as it is named, whatever
//! its name, and a process that opens the database holds the store's lock
//! shared for as long as it is open, even when another process held the
//! lock alone at that moment.

mod support;

use std::io::Cursor;

use nocentraldb::{Db, FileMeta, OpenOptions, Value};
use support::{LOCK, TempDir, now};

/// The test model with `tasks.original`, a stored file.
fn lock() -> String {
    let lock = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""original""#));
    lock
}

/// Opens the database in `data`, adds a file and sets it in a task.
fn write_a_file(data: &std::path::Path, key_file: &std::path::Path) {
    let db = now(Db::open(
        OpenOptions::new(&lock()).path(data).key_file(key_file),
    ))
    .unwrap();
    let space = now(db.spaces().create()).unwrap();
    let content = vec![7u8; 3_000];
    let file = now(space
        .files()
        .add(Cursor::new(content), FileMeta::new(3_000)))
    .unwrap();
    now(space.create("tasks", [("original", Value::from(file))])).unwrap();
}

#[cfg(unix)]
#[test]
fn a_directory_whose_name_is_not_utf_8_keeps_its_store_beside_its_database() {
    use std::os::unix::ffi::OsStrExt;
    let dir = TempDir::new("not-utf-8");
    let data = dir.0.join(std::ffi::OsStr::from_bytes(b"d\xFFx"));
    let key_file = dir.join("member.key");
    write_a_file(&data, &key_file);
    let mut names: Vec<_> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [data.file_name().unwrap().to_owned(), "member.key".into()],
        "nothing lies beside the directory"
    );
    assert!(data.join("nocentraldb.sqlite-files").is_dir());
    assert!(data.join("nocentraldb.sqlite-files.lock").is_file());
    now(nocentraldb::delete_database_with(
        &data,
        nocentraldb::DeleteDatabase {
            key_file: Some(key_file),
            ..nocentraldb::DeleteDatabase::default()
        },
    ))
    .unwrap();
    assert_eq!(
        std::fs::read_dir(&dir.0).unwrap().count(),
        0,
        "the database, its store, its lock and its key file are gone"
    );
}

#[test]
fn a_database_opened_while_another_process_cleans_up_holds_the_store_s_lock() {
    let dir = TempDir::new("lock-while-cleaning");
    let data = dir.join("data");
    let key_file = dir.join("member.key");
    write_a_file(&data, &key_file);
    let lock_file = data.join("nocentraldb.sqlite-files.lock");
    // Another process opens the database alone and cleans up: it holds the
    // store's lock exclusively for a moment.
    let other = std::fs::File::open(&lock_file).unwrap();
    other.lock().unwrap();
    let cleaning = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        other.unlock().unwrap();
    });
    let db = now(Db::open(
        OpenOptions::new(&lock()).path(&data).key_file(&key_file),
    ))
    .unwrap();
    cleaning.join().unwrap();
    // A third process now must not find the database closed.
    let third = std::fs::File::open(&lock_file).unwrap();
    assert!(
        third.try_lock().is_err(),
        "the open database holds the store's lock shared"
    );
    drop(db);
    assert!(
        third.try_lock().is_ok(),
        "closed, it holds the lock no more"
    );
}

#[test]
fn a_later_chunk_that_does_not_open_fails_the_read_after_the_reader_opened() {
    use std::io::Read;
    let dir = TempDir::new("later-chunk");
    let data = dir.join("data");
    let key_file = dir.join("member.key");
    let db = now(Db::open(
        OpenOptions::new(&lock()).path(&data).key_file(&key_file),
    ))
    .unwrap();
    let space = now(db.spaces().create()).unwrap();
    let file = now(space
        .files()
        .add(Cursor::new(vec![9u8; 300_000]), FileMeta::new(300_000)))
    .unwrap();
    let path = data
        .join("nocentraldb.sqlite-files")
        .join(space.id().to_string())
        .join(file.id());
    let mut sealed = std::fs::read(&path).unwrap();
    // A byte in the third chunk, well after the first.
    sealed[200_000] ^= 1;
    std::fs::write(&path, sealed).unwrap();

    let mut reader = now(space.files().reader(&file)).unwrap();
    let mut read = Vec::new();
    let failed = reader.read_to_end(&mut read).unwrap_err();
    assert_eq!(failed.kind(), std::io::ErrorKind::InvalidData);
    assert!(!read.is_empty(), "the chunks before it were read");
}
