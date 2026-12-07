//! Concurrent causal versions between two devices (RFC 0009, "The causal
//! version of objects"; NOC-827). A and B each change one task while the
//! network is cut and take its version: each version misses the other's
//! change, so once both hold every change they compare the two as
//! concurrent, and the version each takes then comes after both. Before
//! B holds A's change, B cannot tell, and answers unknown.

use super::support::*;
use crate::members::{AddMember, Role};
use crate::space::Space;
use crate::value::Value;
use crate::{Db, ObjectId, Order, Version};

/// Device A, which creates the space.
const A: Who = 1;
/// Device B, which A adds.
const B: Who = 2;

/// A's space with a task, B added as a writer and holding the task.
async fn shared_task(a: &Db, b: &Db) -> (Space, Space, ObjectId) {
    let project = now(a.spaces().create()).unwrap();
    let task = now(project.write(|tx| {
        tx.create("tasks", [("title", Value::from("first"))])?;
        Ok(())
    }))
    .unwrap()
    .ids[0];
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(project.members().add(&now(b.invitation()), writer)).unwrap();
    synced(a).await;
    let mut on_b = Err(());
    eventually("B holds the task", || {
        on_b = now(b.spaces().get(project.id())).map_err(|_| ());
        on_b.as_ref()
            .is_ok_and(|space| now(space.get("tasks", task)).unwrap().is_some())
    })
    .await;
    (project, on_b.unwrap(), task)
}

fn retitle(space: &Space, task: ObjectId, title: &str) -> Version {
    now(space.update("tasks", task, [("title", Value::from(title))])).unwrap();
    now(space.version(&[task])).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_taken_on_two_islands_compare_concurrent_once_both_hold_every_change() {
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;
    let (on_a, on_b, task) = shared_task(&a, &b).await;
    synced(&b).await;

    relay.proxy.cut();
    let of_a = retitle(&on_a, task, "A's title");
    let of_b = retitle(&on_b, task, "B's title");
    // B does not hold A's change yet, so it cannot tell.
    let text_of_a: Version = of_a.to_string().parse().unwrap();
    assert_eq!(
        now(on_b.compare(&of_b, &text_of_a)).unwrap(),
        Order::Unknown
    );
    relay.proxy.restore();

    synced(&a).await;
    synced(&b).await;
    eventually("both devices hold both changes", || {
        now(on_a.compare(&of_a, &of_b)).unwrap() == Order::Concurrent
            && now(on_b.compare(&of_a, &of_b)).unwrap() == Order::Concurrent
    })
    .await;
    let both_on_a = now(on_a.version(&[task])).unwrap();
    let both_on_b = now(on_b.version(&[task])).unwrap();
    assert_eq!(both_on_a, both_on_b);
    assert_eq!(now(on_a.compare(&of_a, &both_on_a)).unwrap(), Order::Before);
    assert_eq!(now(on_b.compare(&both_on_b, &of_b)).unwrap(), Order::After);
}
