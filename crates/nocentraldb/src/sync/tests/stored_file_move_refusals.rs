//! What a move of an object with a stored file refuses, and what ends it
//! unwritten (RFC 0022, "Moving and copying an object"; pm, 2026-12-22,
//! NOC-954): the move's own checks before any copy, an upload that never
//! commits, a move back, a file set while the copies run, a copy refused
//! or failing on the way, a connection that ends, and a move that is
//! dropped. Every refusal leaves both spaces as they were.

use std::time::Duration;

use super::stored_files::{A, B, add, lock, parts_relay, received, share};
use super::support::*;
use crate::members::{AddMember, Role};
use crate::value::Value;
use crate::{Db, ErrorCode, File, FileState, ObjectId};

/// A's spaces `old` and `new`, both shared with `b`.
async fn spaces(relay: &LocalRelay, b: &Db) -> (Db, crate::Space, crate::Space) {
    let a = open_with(A, &relay.url(), &lock()).await;
    let old = now(a.spaces().create()).unwrap();
    share(&a, b, &old).await;
    let new = now(a.spaces().create()).unwrap();
    share(&a, b, &new).await;
    (a, old, new)
}

/// A task in `space` that holds `file`.
fn task_with(space: &crate::Space, file: &File) -> ObjectId {
    now(space.create("tasks", [("original", Value::from(file.clone()))]))
        .unwrap()
        .ids[0]
}

async fn committed(space: &crate::Space) {
    eventually("the files are committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
}

fn move_now(
    old: &crate::Space,
    new: &crate::Space,
    tasks: &[ObjectId],
) -> tokio::task::JoinHandle<Result<crate::Moved, crate::Error>> {
    let read: Vec<_> = tasks
        .iter()
        .map(|task| now(old.get("tasks", *task)).unwrap().unwrap())
        .collect();
    let (old, new) = (old.clone(), new.clone());
    tokio::spawn(async move { old.move_objects(&read, &new).await })
}

async fn ended(
    moving: tokio::task::JoinHandle<Result<crate::Moved, crate::Error>>,
) -> Result<crate::Moved, crate::Error> {
    tokio::time::timeout(Duration::from_secs(20), moving)
        .await
        .expect("the move ends in time")
        .unwrap()
}

/// Neither space holds anything of the move of `task`.
fn nothing_written(old: &crate::Space, new: &crate::Space, task: ObjectId) {
    let read = now(old.get("tasks", task)).unwrap().unwrap();
    assert!(read.moved_to().is_none(), "the old space holds no trace");
    assert!(
        now(new.get("tasks", task)).unwrap().is_none(),
        "the new space holds no create"
    );
}

fn copy_test<R>(db: &Db, f: impl FnOnce(&mut crate::file_copies::CopyTest) -> R) -> R {
    f(&mut crate::db::lock(&db.inner).loads.copy_test)
}

/// Lets the copies a move waits for go, and wakes the session.
fn release(db: &Db) {
    let mut inner = crate::db::lock(&db.inner);
    inner.loads.copy_test.hold = false;
    crate::sync::wake(&inner);
}

async fn queued(db: &Db) {
    eventually("the move waits for a copy", || {
        !crate::db::lock(&db.inner).loads.copies.is_empty()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_of_a_file_the_relay_refused_for_the_quota_fails_at_once() {
    let relay = LocalRelay::with_file_bytes(1_000).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (_a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 5_000));
    eventually("the space waits on the quota", || {
        old.status().current().file_quota
    })
    .await;

    let refused = ended(move_now(&old, &new, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileQuota, "{refused}");
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_back_of_an_object_with_a_stored_file_is_refused_before_any_copy() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 3_000));
    committed(&old).await;
    ended(move_now(&old, &new, &[task])).await.unwrap();
    let asked = copy_test(&a, |test| test.asked);

    let refused = ended(move_now(&new, &old, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed, "{refused}");
    assert_eq!(copy_test(&a, |test| test.asked), asked, "no copy was asked");
    let back = now(new.get("tasks", task)).unwrap().unwrap();
    assert!(back.moved_to().is_none(), "the new space holds no trace");
    let trace = now(old.get("tasks", task)).unwrap().unwrap();
    assert!(trace.moved_to().is_some(), "the old space holds its trace");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_set_while_the_copies_run_is_copied_before_the_move_is_written() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 3_000));
    committed(&old).await;
    copy_test(&a, |test| test.hold = true);
    let moving = move_now(&old, &new, &[task]);
    queued(&a).await;
    let second = add(&old, 4_000);
    now(old.update("tasks", task, [("original", Value::from(second.clone()))])).unwrap();
    release(&a);

    let id = ended(moving).await.unwrap().ids[0];
    let file = now(new.get("tasks", id))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    assert_eq!(file.file_id(), second.file_id());
    assert_eq!(now(new.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(
        copy_test(&a, |test| test.asked),
        2,
        "both files were copied"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reader_offline_is_refused_for_the_role_before_the_relay() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let old = now(a.spaces().create()).unwrap();
    let reader = AddMember {
        role: Role::Reader,
        fingerprint: None,
    };
    now(old.members().add(&now(b.invitation()), reader)).unwrap();
    synced(&a).await;
    let new = now(b.spaces().create()).unwrap();
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    eventually("B receives the task", || received(&b, old.id(), task)).await;
    now(b.sync().pause());

    let theirs = now(b.spaces().get(old.id())).unwrap();
    let refused = ended(move_now(&theirs, &new, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed, "{refused}");
    nothing_written(&theirs, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_the_relay_refuses_for_the_member_is_not_allowed() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    copy_test(&a, |test| test.answer = Some("not_allowed"));

    let refused = ended(move_now(&old, &new, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed, "{refused}");
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_keeps_failing_on_the_way_is_unavailable_after_its_tries() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    copy_test(&a, |test| test.answer = Some("unavailable"));

    let refused = ended(move_now(&old, &new, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    assert_eq!(
        copy_test(&a, |test| test.asked),
        4,
        "asked once and again three times"
    );
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_ends_while_the_move_waits_ends_the_move() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    copy_test(&a, |test| test.hold = true);
    let moving = move_now(&old, &new, &[task]);
    queued(&a).await;
    relay.proxy.cut();

    let refused = ended(moving).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    relay.proxy.restore();
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_move_asks_for_no_copy() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    copy_test(&a, |test| test.hold = true);
    let moving = move_now(&old, &new, &[task]);
    queued(&a).await;
    moving.abort();
    let _ = moving.await;
    release(&a);
    tokio::time::sleep(Duration::from_secs(1)).await;

    assert_eq!(copy_test(&a, |test| test.asked), 0);
    assert!(crate::db::lock(&a.inner).loads.copies.is_empty());
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn several_objects_move_with_each_file_copied_once() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let shared = add(&old, 3_000);
    let tasks = [
        task_with(&old, &shared),
        task_with(&old, &shared),
        task_with(&old, &add(&old, 4_000)),
    ];
    committed(&old).await;

    let moved = ended(move_now(&old, &new, &tasks)).await.unwrap();
    assert_eq!(moved.ids.len(), 3);
    assert_eq!(copy_test(&a, |test| test.asked), 2, "each file once");
    for id in moved.ids {
        let file = now(new.get("tasks", id))
            .unwrap()
            .unwrap()
            .get::<File>("original")
            .unwrap()
            .unwrap();
        assert_eq!(now(new.files().open(&file)).unwrap(), FileState::Here);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_into_a_space_the_relay_did_not_admit_ends_at_once() {
    let dir = TempDir::new();
    let url = format!("ws://{}", super::admission::admitting(&dir).await);
    // The account space and `old`: the admission's two spaces are spent.
    let options = crate::OpenOptions::new(&lock())
        .in_memory()
        .relay(&url)
        .admission(|identity: String| async move {
            Ok::<_, std::convert::Infallible>(super::admission::sign_files(&identity, 2))
        });
    let a = Db::open_as(options, [A; 32], [A ^ 0x80; 32], account())
        .await
        .unwrap();
    let old = now(a.spaces().create()).unwrap();
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    let new = now(a.spaces().create()).unwrap();
    eventually("the relay refused the new space", || {
        !new.status().current().refused.is_empty()
    })
    .await;

    let refused = ended(move_now(&old, &new, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    assert_eq!(
        refused.to_string(),
        crate::texts::error::MOVE_FILES_NOT_ADMITTED
    );
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_whose_upload_makes_no_progress_ends_after_its_tries() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (_a, old, new) = spaces(&relay, &b).await;
    for port in [relay.addr.port(), relay.proxy.addr.port()] {
        crate::sync::http_faults::set(port, crate::sync::http_faults::Mode::Fail);
    }
    let file = add(&old, 2_000);
    let task = task_with(&old, &file);

    let refused = ended(move_now(&old, &new, &[task])).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    assert_eq!(
        refused.to_string(),
        crate::texts::error::move_file_upload_stuck(file.file_id())
    );
    nothing_written(&old, &new, task);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_while_the_relay_copies_ends_the_move_as_a_lost_connection() {
    let relay = parts_relay().await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let (a, old, new) = spaces(&relay, &b).await;
    let task = task_with(&old, &add(&old, 2_000));
    committed(&old).await;
    // The task's push may still wait for its answer once the file is
    // committed; stalled then, the session would never ask for the copy.
    synced(&a).await;
    relay.proxy.stall();
    let moving = move_now(&old, &new, &[task]);
    eventually("the copy is asked", || {
        copy_test(&a, |test| test.asked) == 1
    })
    .await;
    now(a.sync().pause());

    let refused = ended(moving).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
    assert_eq!(
        refused.to_string(),
        crate::texts::error::MOVE_FILES_CONNECTION_ENDED
    );
    relay.proxy.unstall();
    nothing_written(&old, &new, task);
}
