//! A relay that lost a space's data, emptied or restored (RFC 0007,
//! "Restores and the relay epoch"; NOC-818): a member that is not the
//! space's creator may reconnect first and push the space before its
//! creator re-created it. The relay refuses those pushes with
//! `unknown_space` and `not_member`, which say that the space or the
//! member's membership is missing at the relay, not that the change is
//! bad. Once the creator pushed the space again, the member pushes them
//! again, and every change reaches every device.

use super::support::*;
use crate::id::{ObjectId, SpaceId};
use crate::members::{AddMember, Role};
use crate::value::Value;

const ADMIN: Who = 1;
const MEMBER: Who = 2;

/// Whether `db` holds the task `task` of `space`.
fn holds(db: &crate::Db, space: SpaceId, task: ObjectId) -> bool {
    now(db.spaces().get(space))
        .ok()
        .is_some_and(|space| now(space.get("tasks", task)).unwrap().is_some())
}

/// Writes a task to `space` of `db` and returns its id.
async fn task(db: &crate::Db, space: SpaceId, title: &str) -> ObjectId {
    let space = db.spaces().get(space).await.unwrap();
    space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from(title))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0]
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_relay_was_emptied_a_member_that_reconnects_before_the_creator_pushes_again() {
    let mut relay = LocalRelay::start().await;
    let empty = relay.backup();
    let admin = open(ADMIN, &relay.url()).await;
    let member = open(MEMBER, &relay.url()).await;
    synced(&member).await;

    let project = admin.spaces().create().await.unwrap();
    let space = project.id();
    let first = task(&admin, space, "before the loss").await;
    let invitation = member.invitation().await;
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    project.members().add(&invitation, writer).await.unwrap();
    synced(&admin).await;
    eventually("the member holds the admin's task", || {
        holds(&member, space, first)
    })
    .await;
    synced(&member).await;

    // The relay loses everything while both are away; each writes a task.
    admin.sync().pause().await;
    relay.proxy.cut();
    relay.restore(empty).await;
    let from_admin = task(&admin, space, "the admin's, after the loss").await;
    let from_member = task(&member, space, "the member's, after the loss").await;

    // The member reconnects first: the relay holds no such space, and
    // refuses what the member pushes.
    relay.proxy.restore();
    eventually("the member's push refused", || {
        member.sync().current().refused > 0
    })
    .await;

    // The creator reconnects and pushes the space again; the member then
    // pushes what was refused, and every change reaches every device.
    admin.sync().resume().await;
    eventually("the admin holds the member's task", || {
        holds(&admin, space, from_member)
    })
    .await;
    eventually("the member holds the admin's task", || {
        holds(&member, space, from_admin)
    })
    .await;
    let status = synced(&member).await;
    assert_eq!(status.refused, 0, "no change stays refused");
}
