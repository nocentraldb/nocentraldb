//! Removing a member while an erasure is provisional (NOC-960, for the
//! owner's question NOC-962; RFC 0008, "A provisional erasure in a space
//! with one account"; RFC 0003, "Removing a member and rotating the space
//! key"): the removal and its rotation take effect on the copy and at the
//! relay, so the removed member never holds the fresh generation's key and
//! reads nothing written after its removal.

use std::time::Duration;

use ncdb_core::membership::{ControlBody, Entry};

use super::support::*;
use crate::Value;
use crate::db::{Db, lock};
use crate::members::{AddMember, MemberId, Role};
use crate::object::Object;
use crate::space::Space;

/// The performer, of the simulated account.
const PERFORMER: Who = 1;
/// A second device of the performer's account, which it removes.
const DEVICE: Who = 2;

/// The person Anna, written into `space`, as `space` reads her.
async fn anna(space: &Space) -> Object {
    let id = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    space.get("projects", id).await.unwrap().unwrap()
}

/// Whether `db` holds a person key of `space`.
fn holds_a_person_key(db: &Db, space: &Space) -> bool {
    lock(&db.inner)
        .spaces
        .get(&space.id().0)
        .is_some_and(|state| !state.person_keys.is_empty())
}

/// The entry type of each change the relay refused in `space`, as its
/// copy holds it.
fn refused_entries(db: &Db, space: &Space) -> Vec<&'static str> {
    let refused = space.status().current().refused;
    let inner = lock(&db.inner);
    let log = inner.view.log(space.id().0).expect("the space's log");
    let mut found = Vec::new();
    let mut position = 1;
    while position <= log.head().0 {
        if let Some(change) = log.get(ncdb_core::log::Position(position))
            && refused.iter().any(|r| r.change.0 == change.id())
        {
            let body = ControlBody::decode(&change.header().payload).ok();
            found.push(match body.map(|body| body.entry) {
                Some(Entry::PersonKey(_)) => "person key",
                Some(Entry::KeyChain(_)) => "key chain",
                Some(Entry::KeyEnvelope(_)) => "key envelope",
                Some(Entry::Membership(_)) => "membership",
                _ => "other",
            });
        }
        position += 1;
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_removed_while_an_erasure_is_provisional_reads_nothing_after_it() {
    let relay = LocalRelay::start().await;
    let lock_json = crate::personal_write_tests::lock();
    let performer = open_with(PERFORMER, &relay.url(), &lock_json).await;
    let device = open_with(DEVICE, &relay.url(), &lock_json).await;
    let space = performer.spaces().create().await.unwrap();
    let invitation = device.invitation().await;
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    space.members().add(&invitation, writer).await.unwrap();
    let person = anna(&space).await;
    synced(&performer).await;
    eventually("the device holds the space and its person key", || {
        holds_a_person_key(&device, &space)
    })
    .await;
    let request = performer.erasure_request(&person).await.unwrap();
    let signed = performer.account().sign_off(&request).await.unwrap();
    let erased = performer.erase(&request, &signed.sign_offs).await.unwrap();
    assert!(erased.shreds[0].provisional, "the space has one account");
    synced(&performer).await;

    let removed = MemberId(invitation.key.id());
    space.members().remove(removed).await.unwrap();
    synced(&performer).await;
    let after = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("after the removal"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    let status = synced(&performer).await;

    // The rotation does not re-wrap the provisionally erased person key, so
    // the relay refuses nothing of the removal (NOC-960, NOC-974).
    assert_eq!(status.refused, 0);
    assert!(refused_entries(&performer, &space).is_empty());
    let fresh = {
        let inner = lock(&performer.inner);
        let resolved = inner.spaces[&space.id().0].checks.resolved();
        assert_eq!(resolved.role(removed.0), None, "the device is removed");
        resolved.current_generation().unwrap()
    };
    // The relay serves the space no more to the device, which therefore
    // never holds the fresh generation's key nor reads what follows.
    eventually("the device lists the space without a role", || {
        now(device.spaces().list())
            .unwrap()
            .iter()
            .any(|info| info.id == space.id() && info.role.is_none())
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    {
        let inner = lock(&device.inner);
        let state = &inner.spaces[&space.id().0];
        assert!(state.checks.space_key(fresh).is_none());
    }
    let on_device = device.spaces().get(space.id()).await.unwrap();
    assert!(on_device.get("projects", after).await.unwrap().is_none());
    // The relay's record of Anna's person key stays wrapped under the
    // generation before the removal, which the device holds; the record of
    // the person written after the removal is wrapped under the fresh one.
    let records = relay.person_keys(space.id().0).await;
    let anna_key: Vec<[u8; 16]> = lock(&performer.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .person_keys()
        .filter(|(_, key)| key.shred.is_some())
        .map(|(id, _)| id)
        .collect();
    let old: Vec<_> = records
        .iter()
        .filter(|record| record.generation != fresh)
        .map(|record| record.id.0)
        .collect();
    assert_eq!(old, anna_key);
    assert_eq!(records.len(), 2);
}
