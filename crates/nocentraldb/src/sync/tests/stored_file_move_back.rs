//! A move back of an object with a stored file (RFC 0016, "Its files";
//! RFC 0022, "Moving and copying an object"; NOC-581): the old space's
//! store still holds the file under the same id, so the object reads its
//! file there again, on the mover's device and on another member's. A file
//! set while the object was in the other space is copied back as any moved
//! file is; a device that released its copy loads it from the old space's
//! store. A move into a space that holds a live copy, as after two moves at
//! once, carries its file as any move does.

use std::time::Duration;

use super::stored_files::{A, B, add, bytes, lock, parts_relay, received, share};
use super::support::*;
use crate::value::Value;
use crate::{Db, File, FileState, ObjectId};

/// A's database, a space with a task that holds a committed file of `len`
/// bytes, and a second space; both shared with B.
async fn setup(
    relay: &LocalRelay,
    b: &Db,
    len: usize,
) -> (Db, crate::Space, crate::Space, ObjectId) {
    let a = open_with(A, &relay.url(), &lock()).await;
    let old = now(a.spaces().create()).unwrap();
    share(&a, b, &old).await;
    let new = now(a.spaces().create()).unwrap();
    share(&a, b, &new).await;
    let file = add(&old, len);
    let task = now(old.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    committed(&old).await;
    (a, old, new, task)
}

async fn committed(space: &crate::Space) {
    eventually("the files are committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
}

fn file_of(space: &crate::Space, task: ObjectId) -> File {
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
    task: ObjectId,
) -> Result<ObjectId, crate::Error> {
    let read = now(old.get("tasks", task)).unwrap().unwrap();
    tokio::time::timeout(Duration::from_secs(20), old.move_objects(&[read], new))
        .await
        .expect("the move ends in time")
        .map(|moved| moved.ids[0])
}

async fn kept(space: &crate::Space, file: &File) {
    tokio::time::timeout(Duration::from_secs(20), space.files().keep(file))
        .await
        .expect("keep ends in time")
        .unwrap();
}

fn bytes_of(space: &crate::Space, file: &File) -> Vec<u8> {
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut now(space.files().reader(file)).unwrap(), &mut read).unwrap();
    read
}

/// `space` holds `task` live, and B's copy of it does too.
async fn live_on_both(space: &crate::Space, b: &Db, task: ObjectId) -> crate::Space {
    let here = now(space.get("tasks", task)).unwrap().unwrap();
    assert!(here.moved_to().is_none(), "the task is live again");
    eventually("B holds the task live", || {
        received(b, space.id(), task)
            && now(now(b.spaces().get(space.id())).unwrap().get("tasks", task))
                .unwrap()
                .is_some_and(|task| task.moved_to().is_none())
    })
    .await;
    now(b.spaces().get(space.id())).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_moved_back_object_reads_its_file_in_the_old_space_on_both_devices() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (_a, old, new, task) = setup(&relay, &b, 20_000).await;
    let file = file_of(&old, task);
    moved(&old, &new, task).await.unwrap();

    moved(&new, &old, task).await.unwrap();

    let trace = now(new.get("tasks", task)).unwrap().unwrap();
    assert_eq!(
        trace.moved_to(),
        Some(old.id()),
        "the new space holds the trace"
    );
    assert_eq!(
        file_of(&old, task),
        file,
        "the same file, under the same id"
    );
    assert_eq!(now(old.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(bytes_of(&old, &file), bytes(20_000));
    let theirs = live_on_both(&old, &b, task).await;
    let file = file_of(&theirs, task);
    kept(&theirs, &file).await;
    assert_eq!(bytes_of(&theirs, &file), bytes(20_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_set_while_the_object_was_away_is_read_in_the_old_space_after_a_move_back() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (_a, old, new, task) = setup(&relay, &b, 20_000).await;
    moved(&old, &new, task).await.unwrap();
    let other = add(&new, 30_000);
    now(new.update("tasks", task, [("original", Value::from(other.clone()))])).unwrap();
    committed(&new).await;

    moved(&new, &old, task).await.unwrap();

    let file = file_of(&old, task);
    assert_eq!(file.id(), other.id(), "the file set while it was away");
    assert_eq!(now(old.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(bytes_of(&old, &file), bytes(30_000));
    let theirs = live_on_both(&old, &b, task).await;
    let file = file_of(&theirs, task);
    kept(&theirs, &file).await;
    assert_eq!(bytes_of(&theirs, &file), bytes(30_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_released_its_copy_loads_the_file_from_the_old_space_after_a_move_back() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (_a, old, new, task) = setup(&relay, &b, 20_000).await;
    let file = file_of(&old, task);
    tokio::time::timeout(Duration::from_secs(20), old.files().release(&file))
        .await
        .expect("release ends in time")
        .unwrap();
    moved(&old, &new, task).await.unwrap();

    moved(&new, &old, task).await.unwrap();

    let file = file_of(&old, task);
    assert_eq!(now(old.files().open(&file)).unwrap(), FileState::Remote);
    kept(&old, &file).await;
    assert_eq!(bytes_of(&old, &file), bytes(20_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_into_a_space_that_holds_a_live_copy_after_two_moves_at_once_carries_its_file() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let old = now(a.spaces().create()).unwrap();
    share(&a, &b, &old).await;
    let (t, u) = (
        now(a.spaces().create()).unwrap(),
        now(a.spaces().create()).unwrap(),
    );
    share(&a, &b, &t).await;
    share(&a, &b, &u).await;
    let task = now(old.create("tasks", [("title", Value::from("first"))]))
        .unwrap()
        .ids[0];
    synced(&a).await;
    eventually("B holds the task and both spaces", || {
        received(&b, old.id(), task) && now(b.spaces().get(u.id())).is_ok()
    })
    .await;
    let (theirs_old, theirs_u) = (
        now(b.spaces().get(old.id())).unwrap(),
        now(b.spaces().get(u.id())).unwrap(),
    );

    // A moves the task to T while B, offline, moves it to U: both hold it live.
    relay.proxy.cut();
    let read = now(old.get("tasks", task)).unwrap().unwrap();
    now(old.move_objects(&[read], &t)).unwrap();
    let read = now(theirs_old.get("tasks", task)).unwrap().unwrap();
    now(theirs_old.move_objects(&[read], &theirs_u)).unwrap();
    relay.proxy.restore();
    synced(&a).await;
    synced(&b).await;
    eventually("A holds the task live in U", || received(&a, u.id(), task)).await;
    let file = add(&u, 20_000);
    now(u.update("tasks", task, [("original", Value::from(file.clone()))])).unwrap();
    committed(&u).await;

    moved(&u, &t, task).await.unwrap();

    let there = file_of(&t, task);
    assert_eq!(there.id(), file.id(), "T reads the file the copy in U held");
    assert_eq!(now(t.files().open(&there)).unwrap(), FileState::Here);
    assert_eq!(bytes_of(&t, &there), bytes(20_000));
    let trace = now(u.get("tasks", task)).unwrap().unwrap();
    assert_eq!(trace.moved_to(), Some(t.id()), "U holds the trace");
}
