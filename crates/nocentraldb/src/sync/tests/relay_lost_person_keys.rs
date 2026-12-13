//! The person-key store of a relay that lost everything (RFC 0007,
//! "Restores and the relay epoch"; NOC-841): an emptied relay holds no
//! person-key record, so each member puts the records it wrote once more
//! in the new epoch, and a member that joins afterwards can read the
//! personal fields written before the loss.

use super::support::*;
use crate::Value;
use crate::db::{Db, lock};
use crate::id::ObjectId;
use crate::members::{AddMember, Role};
use crate::space::Space;

const ADMIN: Who = 1;
const MEMBER: Who = 2;
/// How long the relay may take, as the other sync tests wait.
const WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The name of `object` in `space`, once the copy holds the object.
fn name(space: &Space, object: ObjectId) -> Option<String> {
    let object = now(space.get("projects", object)).ok()??;
    object.get::<&str>("name").ok()?.map(str::to_owned)
}

/// Adds the database `who` to `project` as a writer and returns it, on
/// the personal test model.
async fn join(relay: &LocalRelay, who: Who, project: &Space) -> Db {
    let lock_json = crate::personal_write_tests::lock();
    let db = open_with(who, &relay.url(), &lock_json).await;
    let options = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    let invitation = db.invitation().await;
    project.members().add(&invitation, options).await.unwrap();
    db
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_relay_was_emptied_a_member_that_joins_reads_a_personal_field_written_before() {
    let mut relay = LocalRelay::start().await;
    let empty = relay.backup();
    let lock_json = crate::personal_write_tests::lock();
    let admin = open_with(ADMIN, &relay.url(), &lock_json).await;
    let project = admin.spaces().create().await.unwrap();
    let id = project
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    synced(&admin).await;
    held("the relay holds the person-key record", &relay, &project).await;
    eventually("the admin heard the relay took it", || {
        lock(&admin.inner)
            .view
            .waiting_person_key_records()
            .unwrap()
            .is_empty()
    })
    .await;

    // The relay loses everything; the admin reconnects to the empty relay,
    // in a new epoch, and pushes the space again.
    relay.proxy.cut();
    relay.restore(empty).await;
    relay.proxy.restore();
    let start = std::time::Instant::now();
    while relay.log(project.id().0).await.is_empty() {
        assert!(start.elapsed() < WAIT, "the admin pushes the space again");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    synced(&admin).await;

    // A member that joins only now fetches the person key and reads the
    // name written before the loss.
    let member = join(&relay, MEMBER, &project).await;
    synced(&admin).await;
    let on_member = eventually_space(&member, &project).await;
    eventually("the new member reads the name", || {
        name(&on_member, id).as_deref() == Some("Anna Schmidt")
    })
    .await;
}

/// The space `project` on `db`, once `db` holds it.
async fn eventually_space(db: &Db, project: &Space) -> Space {
    eventually("the member holds the space", || {
        now(db.spaces().get(project.id())).is_ok()
    })
    .await;
    db.spaces().get(project.id()).await.unwrap()
}

/// Waits until the relay stores a person-key record of `project`.
async fn held(what: &str, relay: &LocalRelay, project: &Space) {
    let start = std::time::Instant::now();
    while relay.person_keys(project.id().0).await.is_empty() {
        assert!(start.elapsed() < WAIT, "{what}: not in time");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}
