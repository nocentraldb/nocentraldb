//! The person-key store of a relay that lost everything (RFC 0007,
//! "Restores and the relay epoch"; NOC-841): an emptied relay holds no
//! person-key record, so each member puts the records it wrote once more
//! in the new epoch, and a member that joins afterwards can read the
//! personal fields written before the loss. The relay keeps one record per
//! person key, so after a rotation the member puts only its newest record
//! of the key.

use super::support::*;
use crate::Value;
use crate::db::{Db, lock};
use crate::id::ObjectId;
use crate::members::{AddMember, MemberId, Role};
use crate::space::Space;

const ADMIN: Who = 1;
const MEMBER: Who = 2;
const GUEST: Who = 3;
/// How long the relay may take, as the other sync tests wait.
const WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The name of `object` in `space`, once the copy holds the object.
fn name(space: &Space, object: ObjectId) -> Option<String> {
    let object = now(space.get("projects", object)).ok()??;
    object.get::<&str>("name").ok()?.map(str::to_owned)
}

/// Opens the database `who` on the personal test model, adds it to
/// `project` as a writer and returns it.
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

/// Writes a project with the personal name `name` to `project` and
/// returns its id.
async fn person(project: &Space, name: &str) -> ObjectId {
    project
        .write(|tx| {
            tx.create("projects", [("name", Value::from(name))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0]
}

/// [`person`] for Anna.
async fn anna(project: &Space) -> ObjectId {
    person(project, "Anna Schmidt").await
}

/// Waits until `db` heard that the relay took every record it wrote.
async fn put(db: &Db) {
    eventually("the relay took every record", || {
        lock(&db.inner)
            .view
            .waiting_person_key_records()
            .unwrap()
            .is_empty()
    })
    .await;
}

/// Waits until the relay stores a record of `project` under a generation
/// for which `wanted` holds.
async fn stored(relay: &LocalRelay, project: &Space, wanted: impl Fn(u64) -> bool) {
    let start = std::time::Instant::now();
    loop {
        let records = relay.person_keys(project.id().0).await;
        if records.iter().any(|record| wanted(record.generation)) {
            return;
        }
        assert!(start.elapsed() < WAIT, "the relay stores the record");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// The relay loses what came after `backup`, all of it for a backup of
/// the empty relay; `admin`, the creator, reconnects in a new epoch and
/// pushes `project` again.
async fn wipe(relay: &mut LocalRelay, backup: TempDir, admin: &Db, project: &Space) {
    let held = relay.log(project.id().0).await.len();
    relay.proxy.cut();
    relay.restore(backup).await;
    relay.proxy.restore();
    let start = std::time::Instant::now();
    while relay.log(project.id().0).await.len() < held {
        assert!(start.elapsed() < WAIT, "the admin pushes the space again");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    synced(admin).await;
}

/// A member that joins `project` only now fetches the person key and
/// reads `wanted`, the name of `id`, written before the loss.
async fn joins_and_reads(
    relay: &LocalRelay,
    admin: &Db,
    project: &Space,
    id: ObjectId,
    wanted: &str,
) {
    let member = join(relay, MEMBER, project).await;
    synced(admin).await;
    eventually("the member holds the space", || {
        now(member.spaces().get(project.id())).is_ok()
    })
    .await;
    let on_member = member.spaces().get(project.id()).await.unwrap();
    eventually("the new member reads the name", || {
        name(&on_member, id).as_deref() == Some(wanted)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_relay_was_emptied_a_member_that_joins_reads_a_personal_field_written_before() {
    let mut relay = LocalRelay::start().await;
    let empty = relay.backup();
    let lock_json = crate::personal_write_tests::lock();
    let admin = open_with(ADMIN, &relay.url(), &lock_json).await;
    let project = admin.spaces().create().await.unwrap();
    let id = anna(&project).await;
    synced(&admin).await;
    stored(&relay, &project, |_| true).await;
    put(&admin).await;

    wipe(&mut relay, empty, &admin, &project).await;
    joins_and_reads(&relay, &admin, &project, id, "Anna Schmidt").await;
}

/// After a rotation the admin keeps two records of Anna's person key. A
/// relay restored to a point after the rotation holds the newer one, so
/// the admin puts only that one again, beside the record of Bob, written
/// after the restore point: the older would make the relay refuse the
/// whole request, Bob's record with it.
#[tokio::test(flavor = "multi_thread")]
async fn after_a_rotation_and_a_restore_the_member_puts_only_its_newest_record_of_a_key() {
    let mut relay = LocalRelay::start().await;
    let lock_json = crate::personal_write_tests::lock();
    let admin = open_with(ADMIN, &relay.url(), &lock_json).await;
    let project = admin.spaces().create().await.unwrap();
    let guest = join(&relay, GUEST, &project).await;
    anna(&project).await;
    synced(&admin).await;
    stored(&relay, &project, |_| true).await;
    put(&admin).await;
    let first = relay.person_keys(project.id().0).await[0].generation;

    // The removal rotates the key; the admin re-wraps the person key
    // under the fresh generation and keeps both of its records.
    let removed = MemberId(lock(&guest.inner).member.key().id());
    project.members().remove(removed).await.unwrap();
    synced(&admin).await;
    stored(&relay, &project, |generation| generation != first).await;
    put(&admin).await;
    let kept = lock(&admin.inner)
        .view
        .person_key_records(project.id().0)
        .unwrap();
    assert_eq!(kept.len(), 2, "the admin keeps both records");

    // The restore point; Bob is written after it.
    let backup = relay.backup();
    let bob = person(&project, "Bob Meier").await;
    synced(&admin).await;
    put(&admin).await;

    wipe(&mut relay, backup, &admin, &project).await;
    joins_and_reads(&relay, &admin, &project, bob, "Bob Meier").await;
}
