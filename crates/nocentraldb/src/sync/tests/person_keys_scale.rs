//! A space of 2500 persons, each with a person key of its own, as after
//! the bulk import that left a desktop stuck (NOC-1025): the member that
//! wrote them puts every record in requests that each fit into one
//! message, and a member that joins fetches every page of `person-keys`
//! and reads every personal field. No message either member sends is
//! larger than RFC 0007 allows. With NCDB_TEST_RELAY=lambda it runs
//! through the relay's Lambda handler behind the local stand-in for API
//! Gateway, which closes a connection on a larger message as AWS does.

use std::time::{Duration, Instant};

use super::support::*;
use crate::Value;
use crate::db::{Db, lock};
use crate::id::ObjectId;
use crate::members::{AddMember, Role};
use crate::space::Space;
use crate::sync::wire::{MAX_MESSAGE, MAX_TEXT};

const ADMIN: Who = 1;
const MEMBER: Who = 2;
/// The persons of the space: more than the 2134 of the import.
const PERSONS: usize = 2500;
/// The persons written in one transaction.
const BATCH: usize = 100;
/// How long each step may take with them all, in a debug build while
/// `pnpm gates` runs every other suite beside it: alone the whole test
/// takes about three minutes, and a member's join took more than three
/// minutes under that load.
const WAIT: Duration = Duration::from_secs(600);

async fn within(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < WAIT, "{what}: not in time");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The name of person `n`.
fn name_of(n: usize) -> String {
    format!("Person {n:04}")
}

/// The largest message `db` sent to the relay so far, and the largest it
/// received, in bytes.
fn largest(db: &Db) -> [usize; 2] {
    lock(&db.inner)
        .sync
        .as_ref()
        .map_or([0, 0], |sync| [sync.largest_sent, sync.largest_received])
}

/// Writes the projects of every person to `project`, each with its
/// personal name, and returns their ids in order.
async fn persons(project: &Space) -> Vec<ObjectId> {
    let mut ids = Vec::with_capacity(PERSONS);
    for start in (0..PERSONS).step_by(BATCH) {
        let written = project
            .write(|tx| {
                for n in start..start + BATCH {
                    tx.create("projects", [("name", Value::from(name_of(n)))])?;
                }
                Ok(())
            })
            .await
            .unwrap();
        ids.extend(written.ids);
    }
    ids
}

fn name(space: &Space, object: ObjectId) -> Option<String> {
    let object = now(space.get("projects", object)).ok()??;
    object.get::<&str>("name").ok()?.map(str::to_owned)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_of_2500_person_keys_is_put_and_fetched_back_in_messages_that_fit() {
    let relay = LocalRelay::start().await;
    let lock_json = crate::personal_write_tests::lock();
    let admin = open_with(ADMIN, &relay.url(), &lock_json).await;
    let project = admin.spaces().create().await.unwrap();
    let ids = persons(&project).await;
    assert_eq!(ids.len(), PERSONS);

    within("the relay takes every record", || {
        lock(&admin.inner)
            .view
            .waiting_person_key_records()
            .unwrap()
            .is_empty()
    })
    .await;
    let stored = relay.person_keys(project.id().0).await;
    assert_eq!(stored.len(), PERSONS, "the relay stores every record");

    let member = open_with(MEMBER, &relay.url(), &lock_json).await;
    let invitation = member.invitation().await;
    let options = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    project.members().add(&invitation, options).await.unwrap();
    within("the member holds the space", || {
        now(member.spaces().get(project.id())).is_ok()
    })
    .await;
    let on_member = member.spaces().get(project.id()).await.unwrap();
    within("the member reads every person's name", || {
        ids.iter().all(|id| name(&on_member, *id).is_some())
    })
    .await;
    for (n, id) in ids.iter().enumerate() {
        assert_eq!(name(&on_member, *id), Some(name_of(n)), "person {n}");
    }

    for (who, db) in [("the admin", &admin), ("the member", &member)] {
        for (way, largest) in ["sent", "received"].into_iter().zip(largest(db)) {
            assert!(largest > 0, "{who} {way} messages");
            // The text that carries it is its base64.
            let text = largest.div_ceil(3) * 4;
            assert!(
                largest <= MAX_MESSAGE && text <= MAX_TEXT,
                "{who} {way} a message of {largest} bytes, {text} as text, more than {MAX_TEXT}"
            );
        }
    }
}
