//! A download's lock across stores (pm, 2026-12-21, NOC-853): two stores
//! of one database, as two processes hold them, never download a file at
//! once, and a download that finds the file whole leaves no lock file.

use std::io::Cursor;

use super::{Begun, begin};
use crate::FileMeta;
use crate::db::lock;
use crate::stored_file::{AnyStorage, File, Store};
use crate::sync::tests::beside::open_at;
use crate::sync::tests::support::{TempDir, now};

/// A file of 3 000 bytes that `space` adds.
fn add(space: &crate::Space) -> File {
    now(space
        .files()
        .add(Cursor::new(vec![7u8; 3_000]), FileMeta::new(3_000)))
    .unwrap()
}

/// The lock file of the download of `file` of `space` in the store of
/// `database`.
fn lock_file(database: &std::path::Path, space: crate::SpaceId, file: &File) -> std::path::PathBuf {
    let files = ncdb_core::file_store::layout::directory(database);
    let mut path = files.join(ncdb_core::file_store::layout::part(space.0, file.file_id()));
    path.as_mut_os_string().push(".lock");
    path
}

#[tokio::test(flavor = "multi_thread")]
async fn two_stores_of_one_database_download_a_file_one_at_a_time() {
    let (dir, elsewhere) = (TempDir::new(), TempDir::new());
    let db = open_at(&dir, None).await;
    let other = open_at(&elsewhere, None).await;
    let space = now(db.spaces().create()).unwrap();
    // A file this database does not hold.
    let file = add(&now(other.spaces().create()).unwrap());
    let database = lock(&db.inner).loads.added.database().unwrap();
    // Another process's store of the same database: its own downloads.
    let mut theirs = Store::join(AnyStorage::directory(&database), Default::default());

    let first = begin(&mut lock(&db.inner), space.id().0, &file);
    assert!(matches!(first, Begun::Download(_, Some(_))));
    let second = {
        let mut inner = lock(&db.inner);
        std::mem::swap(inner.files.as_mut().unwrap(), &mut theirs);
        let second = begin(&mut inner, space.id().0, &file);
        std::mem::swap(inner.files.as_mut().unwrap(), &mut theirs);
        second
    };
    assert!(
        matches!(second, Begun::Running),
        "the other store finds the download running"
    );
    drop(first);
    let mut inner = lock(&db.inner);
    std::mem::swap(inner.files.as_mut().unwrap(), &mut theirs);
    let third = begin(&mut inner, space.id().0, &file);
    std::mem::swap(inner.files.as_mut().unwrap(), &mut theirs);
    assert!(matches!(third, Begun::Download(_, Some(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_finds_the_file_whole_leaves_no_lock_file() {
    let dir = TempDir::new();
    let db = open_at(&dir, None).await;
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space);
    let database = lock(&db.inner).loads.added.database().unwrap();
    let begun = begin(&mut lock(&db.inner), space.id().0, &file);
    assert!(matches!(begun, Begun::Here));
    assert!(!lock_file(&database, space.id(), &file).exists());
}
