//! An added file's reference kept in `stored_files` until a write sets it
//! (RFC 0022, "What it records"; NOC-1075): `space.files().add` keeps the
//! reference, with its key, and when it was added; the write that sets the
//! file, into a field or a personal field, clears both.

use std::io::Cursor;

use crate::value::Value;
use crate::{Db, File, FileMeta, OpenOptions};

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// The test model with `tasks.original`, a stored file, and
/// `projects.scan`, a personal one.
fn lock() -> String {
    LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    )
    .replacen(
        r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" }"#,
        r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" },
        "scan": { "personal": { "person": "self" }, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
        1,
    )
}

fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

fn add(space: &crate::Space, len: usize) -> File {
    let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    now(space
        .files()
        .add(Cursor::new(bytes), FileMeta::new(len as u64)))
    .unwrap()
}

/// The reference `db` keeps for the unset file `file` of `space`, as it
/// is encoded.
fn kept(db: &Db, space: &crate::Space, file: &File) -> Option<Vec<u8>> {
    crate::db::lock(&db.inner)
        .view
        .unset_stored_file_reference(space.id().0, file.file_id())
        .unwrap()
}

#[test]
fn an_added_file_keeps_its_reference_and_time_until_a_write_sets_it() {
    let db = now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap();
    let space = now(db.spaces().create()).unwrap();
    let before = crate::clock::now_millis();
    let file = add(&space, 3_000);
    assert_eq!(kept(&db, &space, &file), Some(file.reference().encode()));
    let added = crate::db::lock(&db.inner)
        .view
        .unset_stored_files_added()
        .unwrap();
    let [(_, _, Some(at))] = added.as_slice() else {
        panic!("one unset file with its time: {added:?}");
    };
    assert!(*at >= before && *at <= crate::clock::now_millis());

    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();
    assert_eq!(kept(&db, &space, &file), None);
}

#[test]
fn a_file_set_in_a_personal_field_keeps_no_reference() {
    let db = now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap();
    let space = now(db.spaces().create()).unwrap();
    let scan = add(&space, 2_000);
    assert!(kept(&db, &space, &scan).is_some());
    now(space.create("projects", [("scan", Value::from(scan.clone()))])).unwrap();
    assert_eq!(
        kept(&db, &space, &scan),
        None,
        "no key beside the sealed field"
    );
}

/// A file under its own name without a row, as a release killed between
/// the two leaves it, is no file this device holds: the row is what the
/// store holds (RFC 0022, "What it records"; pm, 2026-12-29).
#[test]
fn a_file_without_its_row_is_not_here() {
    let db = now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap();
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space, 1_000);
    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();
    assert_eq!(
        now(space.files().open(&file)).unwrap(),
        crate::FileState::Here
    );
    crate::db::lock(&db.inner)
        .view
        .forget_stored_file(space.id().0, file.file_id())
        .unwrap();
    assert_ne!(
        now(space.files().open(&file)).unwrap(),
        crate::FileState::Here
    );
}
