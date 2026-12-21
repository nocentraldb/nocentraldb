//! A member loads a stored file it received (RFC 0022, "Loading on
//! demand", "What a member sees before the bytes arrive"; RFC 0009,
//! "Files"; NOC-853): `keep` loads it and resolves once it is local,
//! `release` deletes the local copy and refuses one whose upload is open,
//! `save` writes its bytes without keeping them, `open` and `subscribe`
//! give its state, and `db.files().subscribe()` reports each load. The
//! relay server runs these, also under the Lambda harness, which serves
//! no downloads of stored files.

use std::io::Read;
use std::time::Duration;

use futures_util::StreamExt;

use super::stored_files::{A, B, add, bytes, lock, parts_relay, received, share};
use super::support::*;
use crate::value::Value;
use crate::{Db, ErrorCode, File, FileState};

/// A writes a task with a file of `len` bytes into a space it shares with
/// B; once B received the task, both databases, A's space, B's copy of
/// the file and A's own.
async fn received_file(relay: &LocalRelay, len: usize) -> (Db, Db, crate::Space, File, File) {
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let mine = add(&space, len);
    let task = now(space.create("tasks", [("original", Value::from(mine.clone()))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    eventually("A's file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    let theirs = now(now(b.spaces().get(space.id())).unwrap().get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    (a, b, space, theirs, mine)
}

fn read_all(space: &crate::Space, file: &File) -> Vec<u8> {
    let mut read = Vec::new();
    now(space.files().reader(file))
        .unwrap()
        .read_to_end(&mut read)
        .unwrap();
    read
}

async fn within<F: std::future::Future>(what: &str, future: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(20), future)
        .await
        .unwrap_or_else(|_| panic!("{what}: not in time"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_keeps_a_file_it_received_and_reads_it() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 9 * 1024 * 1024).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
    assert!(!now(theirs.files().info(&file)).unwrap().local);

    within("keep", theirs.files().keep(&file)).await.unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(read_all(&theirs, &file), bytes(9 * 1024 * 1024));
    assert!(now(b.files().local_size()).unwrap() > 9 * 1024 * 1024);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_deletes_a_kept_copy_and_keep_loads_it_again() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    within("keep", theirs.files().keep(&file)).await.unwrap();

    now(theirs.files().release(&file)).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
    assert_eq!(now(b.files().local_size()).unwrap(), 0);
    // The reference stays: keep loads the file again.
    within("keep again", theirs.files().keep(&file))
        .await
        .unwrap();
    assert_eq!(read_all(&theirs, &file), bytes(100_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn release_refuses_a_file_whose_upload_is_open() {
    let db = Db::open(crate::OpenOptions::new(&lock()).in_memory())
        .await
        .unwrap();
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space, 3_000);
    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();
    let refused = now(space.files().release(&file)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed, "{refused}");
    assert_eq!(now(space.files().open(&file)).unwrap(), FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn save_writes_a_file_without_keeping_it() {
    let relay = parts_relay().await;
    let (_a, b, space, file, mine) = received_file(&relay, 200_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let mut saved = Vec::new();
    within("save", theirs.files().save(&file, &mut saved))
        .await
        .unwrap();
    assert_eq!(saved, bytes(200_000));
    assert!(!now(theirs.files().info(&file)).unwrap().local);
    assert_eq!(now(b.files().local_size()).unwrap(), 0);

    // A local file saves from the store.
    let mut ours = Vec::new();
    within("save a local file", space.files().save(&mine, &mut ours))
        .await
        .unwrap();
    assert_eq!(ours, bytes(200_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_relay_does_not_hold_reads_waiting_and_keep_waits() {
    let relay = LocalRelay::with_file_bytes(1_000).await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = add(&space, 5_000);
    let task = now(space.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let file = now(theirs.get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    let keep = {
        let theirs = theirs.clone();
        let file = file.clone();
        tokio::spawn(async move { theirs.files().keep(&file).await })
    };
    eventually("B reads the file as waiting", || {
        now(theirs.files().open(&file)).unwrap() == FileState::Waiting
    })
    .await;
    assert!(!keep.is_finished(), "keep resolves once the file is local");
    keep.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_follows_a_file_s_state_and_every_load() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let mut states = theirs.files().subscribe(&file);
    let mut loads = b.files().subscribe();
    assert_eq!(
        within("the first state", states.next()).await,
        Some(FileState::Remote)
    );

    within("keep", theirs.files().keep(&file)).await.unwrap();
    let mut last = None;
    while last != Some(FileState::Here) {
        last = within("the state follows the load", states.next()).await;
    }
    let event = within("the load is reported", loads.next()).await.unwrap();
    assert_eq!(event.space, space.id());
    assert_eq!(event.file, file);
    assert_eq!(event.state, FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_whose_bytes_do_not_open_reads_damaged_naming_the_writer() {
    let relay = parts_relay().await;
    let (a, b, space, file, _) = received_file(&relay, 100_000).await;
    rusqlite::Connection::open(relay.dir.database())
        .unwrap()
        .execute_batch("UPDATE file_parts SET bytes = zeroblob(length(bytes))")
        .unwrap();
    let theirs = now(b.spaces().get(space.id())).unwrap();

    let refused = within("keep", theirs.files().keep(&file))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileDamaged, "{refused}");
    assert_eq!(
        now(theirs.files().open(&file)).unwrap(),
        FileState::Damaged { author: a.member() }
    );
}
