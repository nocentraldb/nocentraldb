//! A stored file and later edits (RFC 0016, "Later edits"; RFC 0022,
//! "Moving and copying an object"; pm, 2026-12-20, NOC-853): a later edit
//! that sets a stored file of the old space is read with that space, so
//! carrying it over into the new space is refused, as a write of a file of
//! another space is.

use std::io::Cursor;

use super::support::*;
use crate::members::{AddMember, Role};
use crate::value::Value;
use crate::{Db, File, FileMeta, ObjectId};

const A: Who = 1;
const B: Who = 2;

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

fn add(space: &crate::Space, len: usize) -> File {
    let bytes: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    now(space
        .files()
        .add(Cursor::new(bytes), FileMeta::new(len as u64)))
    .unwrap()
}

fn received(b: &Db, space: crate::SpaceId, task: ObjectId) -> bool {
    let Ok(space) = now(b.spaces().get(space)) else {
        return false;
    };
    now(space.get("tasks", task)).unwrap().is_some()
}

async fn share(a: &Db, b: &Db, space: &crate::Space) {
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(b.invitation()), writer)).unwrap();
    synced(a).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_later_edit_that_sets_a_stored_file_is_not_carried_over() {
    let relay = LocalRelay::start().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let project = now(a.spaces().create()).unwrap();
    let task = now(project.create("tasks", [("title", Value::from("first"))]))
        .unwrap()
        .ids[0];
    share(&a, &b, &project).await;
    eventually("B holds the task", || received(&b, project.id(), task)).await;
    let on_b = now(b.spaces().get(project.id())).unwrap();
    let private = now(a.spaces().create()).unwrap();
    synced(&a).await;

    // B sets a file of the old space while A moves the task away.
    relay.proxy.cut();
    let read = now(project.get("tasks", task)).unwrap().unwrap();
    now(project.move_objects(&[read], &private)).unwrap();
    let file = add(&on_b, 4_000);
    now(on_b.update("tasks", task, [("original", Value::from(file))])).unwrap();
    relay.proxy.restore();
    synced(&a).await;
    synced(&b).await;

    let mut later = Vec::new();
    eventually("A lists the later edit", || {
        later = now(project.moves().later_edits()).unwrap();
        !later.is_empty()
    })
    .await;
    let refused = now(project.moves().carry_over(&later[0].edits)).unwrap_err();
    assert_eq!(refused.code(), crate::ErrorCode::InvalidValue, "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_another_member_added_is_refused_in_the_same_space() {
    let relay = LocalRelay::start().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let project = now(a.spaces().create()).unwrap();
    share(&a, &b, &project).await;
    let mut on_b = Err(());
    eventually("B holds the space", || {
        on_b = now(b.spaces().get(project.id())).map_err(|_| ());
        on_b.is_ok()
    })
    .await;
    let on_b = on_b.unwrap();

    // A's store holds the file, B's does not: the same space, another store.
    let file = add(&project, 2_000);
    let refused = now(on_b.create("tasks", [("original", Value::from(file))])).unwrap_err();
    assert_eq!(refused.code(), crate::ErrorCode::InvalidValue, "{refused}");
}
