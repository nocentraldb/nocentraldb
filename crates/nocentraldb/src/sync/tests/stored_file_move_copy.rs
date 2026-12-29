//! A move of an object that holds a stored file (RFC 0022, "Moving and
//! copying an object"; RFC 0016, "Its files"; pm, 2026-12-22, NOC-954):
//! before the move is written, the relay copies each of its files into the
//! new space's store, and a device that holds a file keeps a copy of its
//! own there. A copy the relay refuses, or a relay out of reach, leaves the
//! move unwritten; a file whose upload is open goes up first.

use std::time::Duration;

use super::super::http_faults::Mode;
use super::stored_files::{A, B, add, bytes, held, lock, parts, parts_relay, received, share};
use super::support::*;
use crate::value::Value;
use crate::{Db, ErrorCode, File, FileState};

/// A's database, a space with a task that holds a file of `len` bytes,
/// and a second space; both shared with B.
async fn setup(
    relay: &LocalRelay,
    b: &Db,
    len: usize,
) -> (Db, crate::Space, crate::Space, crate::ObjectId) {
    let a = open_with(A, &relay.url(), &lock()).await;
    let old = now(a.spaces().create()).unwrap();
    share(&a, b, &old).await;
    let new = now(a.spaces().create()).unwrap();
    share(&a, b, &new).await;
    let file = add(&old, len);
    let task = now(old.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    (a, old, new, task)
}

fn file_of(space: &crate::Space, task: crate::ObjectId) -> File {
    now(space.get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap()
}

async fn moved(
    old: &crate::Space,
    new: &crate::Space,
    task: crate::ObjectId,
) -> Result<crate::ObjectId, crate::Error> {
    let read = now(old.get("tasks", task)).unwrap().unwrap();
    tokio::time::timeout(Duration::from_secs(20), old.move_objects(&[read], new))
        .await
        .expect("the move ends in time")
        .map(|moved| moved.ids[0])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_moved_object_s_file_is_copied_and_whole_in_the_new_space() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new, task) = setup(&relay, &b, 100_000).await;
    eventually("A's file is committed", || {
        old.status().current().files_waiting == 0
    })
    .await;

    let id = moved(&old, &new, task).await.unwrap();
    let file = file_of(&new, id);
    assert_eq!(now(new.files().open(&file)).unwrap(), FileState::Here);
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut now(new.files().reader(&file)).unwrap(), &mut read).unwrap();
    assert_eq!(read, bytes(100_000));

    // B loads it from the new space's store at the relay.
    eventually("B receives the moved task", || received(&b, new.id(), id)).await;
    let theirs = now(b.spaces().get(new.id())).unwrap();
    let file = file_of(&theirs, id);
    tokio::time::timeout(Duration::from_secs(20), theirs.files().keep(&file))
        .await
        .expect("keep ends in time")
        .unwrap();
    drop(a);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_this_device_does_not_hold_reads_remote_in_the_new_space() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new, task) = setup(&relay, &b, 10_000).await;
    eventually("A's file is committed", || {
        old.status().current().files_waiting == 0
    })
    .await;
    eventually("B receives the task", || received(&b, old.id(), task)).await;
    eventually("B holds the new space", || {
        now(b.spaces().get(new.id())).is_ok()
    })
    .await;

    let (theirs_old, theirs_new) = (
        now(b.spaces().get(old.id())).unwrap(),
        now(b.spaces().get(new.id())).unwrap(),
    );
    let id = moved(&theirs_old, &theirs_new, task).await.unwrap();
    let file = file_of(&theirs_new, id);
    assert_eq!(
        now(theirs_new.files().open(&file)).unwrap(),
        FileState::Remote
    );
    drop(a);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_whose_copy_the_relay_refuses_for_the_quota_is_not_written() {
    // Room for one copy of the file, not two.
    let relay = LocalRelay::with_file_bytes(8_000).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (_a, old, new, task) = setup(&relay, &b, 5_000).await;
    eventually("A's file is committed", || {
        old.status().current().files_waiting == 0
    })
    .await;

    let refused = moved(&old, &new, task).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileQuota, "{refused}");
    let read = now(old.get("tasks", task)).unwrap().unwrap();
    assert!(read.moved_to().is_none(), "nothing of the move is written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_of_a_stored_file_out_of_reach_of_the_relay_is_unavailable() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new, task) = setup(&relay, &b, 3_000).await;
    eventually("A's file is committed", || {
        old.status().current().files_waiting == 0
    })
    .await;
    now(a.sync().pause());

    let refused = moved(&old, &new, task).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    let read = now(old.get("tasks", task)).unwrap().unwrap();
    assert!(read.moved_to().is_none(), "nothing of the move is written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_of_a_file_whose_upload_is_open_uploads_it_first() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    parts(&relay, Mode::Hold);
    let (_a, old, new, task) = setup(&relay, &b, 20_000).await;
    eventually("A puts the file's parts", || held(&relay) > 0).await;

    let moving = {
        let (old, new) = (old.clone(), new.clone());
        tokio::spawn(async move { moved(&old, &new, task).await })
    };
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!moving.is_finished(), "the move waits for the upload");
    parts(&relay, Mode::Pass);
    let id = moving.await.unwrap().unwrap();

    eventually("B receives the moved task", || received(&b, new.id(), id)).await;
    let theirs = now(b.spaces().get(new.id())).unwrap();
    let file = file_of(&theirs, id);
    tokio::time::timeout(Duration::from_secs(20), theirs.files().keep(&file))
        .await
        .expect("keep ends in time")
        .unwrap();
}
