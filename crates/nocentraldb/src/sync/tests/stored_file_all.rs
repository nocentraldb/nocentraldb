//! A database that keeps every stored file (RFC 0022, "On a member"; pm,
//! 2026-12-21, NOC-853): opened with `FilePolicy::All`, it loads each file
//! its spaces refer to beside the sync, without `keep`, and loads a file
//! `release` deleted again. And whoever's change carries a file's
//! reference, a file whose bytes do not open names the member who wrote it
//! into the space, from the view's references.

use std::time::Duration;

use futures_util::StreamExt;

use super::super::http_faults::{self, Get};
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
    assert_ne!(
        now(theirs.files().open(&file)).unwrap(),
        FileState::Here,
        "release deletes the copy"
    );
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

/// Sets what downloads from `relay` do, at whichever of its ports a URL
/// names.
fn downloads(relay: &LocalRelay, get: Get) {
    http_faults::set_get(relay.addr.port(), get);
    http_faults::set_get(relay.proxy.addr.port(), get);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_whose_object_was_deleted_reads_damaged_naming_its_writer() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let mine = add(&space, 100_000);
    let task = now(space.create("tasks", [("original", Value::from(mine))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    eventually("A's file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let file = now(theirs.get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    now(space.delete("tasks", task)).unwrap();
    eventually("B receives the deletion", || {
        now(theirs.get("tasks", task))
            .unwrap()
            .is_none_or(|object| object.deleted())
    })
    .await;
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

#[tokio::test(flavor = "multi_thread")]
async fn keep_goes_before_the_loads_nothing_waits_for() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_keeping_all(&relay).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    downloads(&relay, Get::Hold);
    for _ in 0..12 {
        written(&space, &b, 1_000).await;
    }
    let wanted = written(&space, &b, 1_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let keep = {
        let theirs = theirs.clone();
        let wanted = wanted.clone();
        tokio::spawn(async move { theirs.files().keep(&wanted).await })
    };
    let key = (space.id().0, wanted.file_id());
    eventually("keep waits", || {
        crate::db::lock(&b.inner)
            .loads
            .wanted
            .get(&key)
            .is_some_and(|w| !w.waiters.is_empty())
    })
    .await;
    let mut loads = b.files().subscribe();
    downloads(&relay, Get::Pass);

    let mut before = 0;
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), loads.next())
            .await
            .expect("a load ends in time")
            .unwrap();
        if event.file == wanted {
            break;
        }
        before += 1;
    }
    // The two that held the downloads, and at most one beside it.
    assert!(
        before <= 3,
        "{before} loads ended before the one keep waits for"
    );
    keep.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_this_member_was_removed_from_is_left_out_of_loading_every_file() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_keeping_all(&relay).await;
    let gone = now(a.spaces().create()).unwrap();
    share(&a, &b, &gone).await;
    let other = now(a.spaces().create()).unwrap();
    share(&a, &b, &other).await;
    // The download waits, so the file is asked for again later.
    downloads(&relay, Get::Status(404));
    let file = written(&gone, &b, 1_000).await;
    let key = (gone.id().0, file.file_id());
    let theirs = now(b.spaces().get(gone.id())).unwrap();
    eventually("the file waits", || {
        now(theirs.files().open(&file)).unwrap() == FileState::Waiting
    })
    .await;
    now(gone.members().remove(b.member())).unwrap();
    eventually("B's load is refused", || {
        !crate::db::lock(&b.inner).loads.wanted.contains_key(&key)
    })
    .await;
    let fetched = || crate::db::lock(&b.inner).loads.fetched.get(&key).copied();
    let before = fetched();

    // New changes in another space make B look at the references again.
    for title in ["one", "two", "three"] {
        let task = now(other.create("tasks", [("title", Value::from(title))]))
            .unwrap()
            .ids[0];
        eventually("B receives the task", || received(&b, other.id(), task)).await;
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(fetched(), before, "the space is left out");
}
