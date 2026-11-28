//! A move back between two devices through the relay (RFC 0016, "Moving
//! back, and moving again"; NOC-562). A moves a task from P to S and back.
//! B, a member of both spaces, reads the task live in P with S's values and
//! a trace in S, whether it holds both spaces throughout, or holds S, and
//! with it the move back's half there, before it gets P and the first move.

use super::support::*;
use crate::db::Db;
use crate::id::ObjectId;
use crate::members::{AddMember, Role};
use crate::space::Space;
use crate::value::Value;

const A: Who = 1;
const B: Who = 2;

async fn add(space: &Space, b: &Db) {
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(b.invitation()), writer)).unwrap();
}

/// B's copy of `space`, once it holds the task `task` as `done` says.
async fn on_b(
    b: &Db,
    space: &Space,
    task: ObjectId,
    done: impl Fn(&crate::Object) -> bool,
) -> Space {
    let mut held = Err(());
    eventually("B holds the task as expected", || {
        held = now(b.spaces().get(space.id())).map_err(|_| ());
        held.as_ref().is_ok_and(|space| {
            now(space.get("tasks", task))
                .unwrap()
                .is_some_and(|object| done(&object))
        })
    })
    .await;
    held.unwrap()
}

/// Moves `task` from `from` to `to` on A.
fn move_task(from: &Space, to: &Space, task: ObjectId) {
    let read = now(from.get("tasks", task)).unwrap().unwrap();
    now(from.move_objects(&[read], to)).unwrap();
}

/// A's task in `p`, with a title and a tag, moved to `s`, retitled there,
/// and moved back.
fn there_and_back(p: &Space, s: &Space) -> ObjectId {
    let task = now(p.create(
        "tasks",
        [
            ("title", Value::from("first")),
            ("tags", Value::add(["docs"])),
        ],
    ))
    .unwrap()
    .ids[0];
    move_task(p, s, task);
    now(s.update("tasks", task, [("title", Value::from("second"))])).unwrap();
    move_task(s, p, task);
    task
}

fn is_live_with_second(object: &crate::Object) -> bool {
    object.moved_to().is_none() && object.get::<&str>("title").unwrap() == Some("second")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_of_both_spaces_reads_the_task_live_in_the_old_space_after_a_move_back() {
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;
    let p = now(a.spaces().create()).unwrap();
    let s = now(a.spaces().create()).unwrap();
    add(&p, &b).await;
    add(&s, &b).await;

    let task = there_and_back(&p, &s);
    synced(&a).await;

    let p_on_b = on_b(&b, &p, task, is_live_with_second).await;
    let back = now(p_on_b.get("tasks", task)).unwrap().unwrap();
    assert_eq!(back.get::<&[Value]>("tags").unwrap().unwrap().len(), 1);
    let s_on_b = on_b(&b, &s, task, |o| o.moved_to() == Some(p.id())).await;
    assert_eq!(
        now(s_on_b.get("tasks", task))
            .unwrap()
            .unwrap()
            .get::<&str>("title")
            .unwrap(),
        None
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_that_sees_the_move_back_before_the_first_move_reads_the_same() {
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;
    let p = now(a.spaces().create()).unwrap();
    let s = now(a.spaces().create()).unwrap();
    let task = there_and_back(&p, &s);

    // B gets S first: the task arrived from P and moved back to it.
    add(&s, &b).await;
    synced(&a).await;
    on_b(&b, &s, task, |o| o.moved_to() == Some(p.id())).await;
    // Then P, with the first move and the move back.
    add(&p, &b).await;
    synced(&a).await;

    on_b(&b, &p, task, is_live_with_second).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_made_in_the_old_space_after_the_first_move_stays_a_concurrent_conflict() {
    // B retitles the task in P while it is offline and A moves it to S: a
    // later edit, which A's move back did not see. It stays a conflict of
    // the title in P, identifiable, and the next move names it.
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;
    let p = now(a.spaces().create()).unwrap();
    let s = now(a.spaces().create()).unwrap();
    add(&p, &b).await;
    let task = now(p.create("tasks", [("title", Value::from("first"))]))
        .unwrap()
        .ids[0];
    synced(&a).await;
    let p_on_b = on_b(&b, &p, task, |o| o.moved_to().is_none()).await;

    relay.proxy.cut();
    move_task(&p, &s, task);
    now(p_on_b.update("tasks", task, [("title", Value::from("offline"))])).unwrap();
    relay.proxy.restore();
    synced(&a).await;
    synced(&b).await;
    let log = relay.log(p.id().0).await;
    eventually("A holds B's later edit", || {
        let inner = crate::db::lock(&a.inner);
        log.iter()
            .all(|id| inner.view.relay_position(p.id().0, *id).is_some())
    })
    .await;
    now(s.update("tasks", task, [("title", Value::from("second"))])).unwrap();
    move_task(&s, &p, task);

    let third = now(a.spaces().create()).unwrap();
    let read = now(p.get("tasks", task)).unwrap().unwrap();
    let moved = now(p.move_objects(&[read], &third)).unwrap();
    assert_eq!(moved.conflicts, [(task, "title".to_owned())]);
}
