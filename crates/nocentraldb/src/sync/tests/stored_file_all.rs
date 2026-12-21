//! A database that keeps every stored file (RFC 0022, "On a member"; pm,
//! 2026-12-21, NOC-853): opened with `FilePolicy::All`, it loads each file
//! its spaces refer to beside the sync, without `keep`, and loads a file
//! `release` deleted again. And whoever's change carries a file's
//! reference, a file whose bytes do not open names the member who wrote it
//! into the space, from the view's references.

use std::time::Duration;

use super::stored_files::{A, B, add, lock, parts_relay, received, share};
use super::support::*;
use crate::value::Value;
use crate::{Db, ErrorCode, File, FilePolicy, FileState};

/// B's database, keeping every stored file.
async fn open_keeping_all(relay: &LocalRelay) -> Db {
    let options = crate::OpenOptions::new(&lock())
        .in_memory()
        .relay(&relay.url())
        .files(FilePolicy::All);
    Db::open_as(options, [B; 32], [B ^ 0x80; 32], account())
        .await
        .expect("the test lock opens")
}

/// A writes a task with a file of `len` bytes into `space`; B's copy of
/// the file once B received the task.
async fn written(space: &crate::Space, b: &Db, len: usize) -> File {
    let file = add(space, len);
    let task = now(space.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(b, space.id(), task)).await;
    now(now(b.spaces().get(space.id())).unwrap().get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap()
}

/// Waits until B's copy of `space` reads `file` as here.
async fn until_here(b: &Db, space: crate::SpaceId, file: &File) {
    let theirs = now(b.spaces().get(space)).unwrap();
    let wait = Duration::from_secs(20);
    let start = std::time::Instant::now();
    while now(theirs.files().open(file)).unwrap() != FileState::Here {
        assert!(start.elapsed() < wait, "the file is not loaded in time");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_that_keeps_every_file_loads_each_file_its_spaces_refer_to() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_keeping_all(&relay).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let first = written(&space, &b, 100_000).await;
    let second = written(&space, &b, 9 * 1024 * 1024).await;

    until_here(&b, space.id(), &first).await;
    until_here(&b, space.id(), &second).await;
    assert!(now(b.files().local_size()).unwrap() > 9 * 1024 * 1024);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_that_keeps_every_file_loads_a_released_file_again() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_keeping_all(&relay).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = written(&space, &b, 100_000).await;
    until_here(&b, space.id(), &file).await;

    let theirs = now(b.spaces().get(space.id())).unwrap();
    now(theirs.files().release(&file)).unwrap();
    until_here(&b, space.id(), &file).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_on_demand_stays_remote_without_keep() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = written(&space, &b, 100_000).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_another_member_wrote_into_a_second_field_reads_damaged_naming_its_uploader() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = written(&space, &b, 100_000).await;
    eventually("A's file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    // B writes A's file into a task of its own.
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let copy = now(theirs.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    let file = now(theirs.get("tasks", copy))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    rusqlite::Connection::open(relay.dir.database())
        .unwrap()
        .execute_batch("UPDATE file_parts SET bytes = zeroblob(length(bytes))")
        .unwrap();

    let refused = tokio::time::timeout(Duration::from_secs(20), theirs.files().keep(&file))
        .await
        .expect("keep ends in time")
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileDamaged, "{refused}");
    assert_eq!(
        now(theirs.files().open(&file)).unwrap(),
        FileState::Damaged { author: a.member() }
    );
}
