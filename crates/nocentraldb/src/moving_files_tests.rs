//! The device's own copy of a moved stored file (RFC 0022, "Moving and
//! copying an object"; NOC-853): a file held whole gets a copy name only
//! when the new space does not hold it already, and a file that has no
//! name is not copied here, so the move goes on and the file reads
//! `remote` in the new space, where the relay holds it.

use std::collections::BTreeSet;
use std::io::Cursor;

use ncdb_core::file_store::Local;

use crate::moving_files::{CopyNames, copy_here, prepare_copies};
use crate::{Db, FileMeta, OpenOptions};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

/// A database with two spaces, and a file held whole in the first.
fn held() -> (
    Db,
    crate::Space,
    crate::Space,
    ncdb_core::sealed_file::FileId,
) {
    let db = now(Db::open(OpenOptions::new(LOCK).in_memory())).unwrap();
    let (old, new) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let bytes = vec![7u8; 3_000];
    let file = now(old.files().add(Cursor::new(bytes), FileMeta::new(3_000))).unwrap();
    let id = file.file_id();
    (db, old, new, id)
}

fn local(db: &Db, space: &crate::Space, id: ncdb_core::sealed_file::FileId) -> Local {
    let inner = crate::db::lock(&db.inner);
    let store = inner.files.as_ref().expect("an in-memory store");
    store.local(space.id().0, id).unwrap()
}

#[test]
fn a_file_without_a_copy_name_is_not_copied_here_and_the_move_goes_on() {
    let (db, old, new, id) = held();
    let mut inner = crate::db::lock(&db.inner);
    let copied = copy_here(
        &mut inner,
        old.id().0,
        new.id().0,
        &BTreeSet::from([id]),
        &CopyNames::new(),
    );
    drop(inner);
    assert!(copied.is_ok(), "{copied:?}");
    assert_ne!(local(&db, &new, id), Local::Here, "no copy here");
    assert_eq!(local(&db, &old, id), Local::Here);
}

#[test]
fn a_file_the_new_space_holds_already_gets_no_copy_name() {
    let (db, old, new, id) = held();
    let files = BTreeSet::from([id]);
    let (prepared, names) = now(prepare_copies(&old, new.id().0, &files)).unwrap();
    assert_eq!(names.len(), 1, "a name for the file held whole");
    let mut inner = crate::db::lock(&db.inner);
    copy_here(&mut inner, old.id().0, new.id().0, &files, &names).unwrap();
    drop((inner, prepared, names));
    assert_eq!(local(&db, &new, id), Local::Here);

    let (_prepared, names) = now(prepare_copies(&old, new.id().0, &files)).unwrap();
    assert!(names.is_empty(), "no name once the new space holds it");
}
