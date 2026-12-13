//! A rotation in a space with an erased person (RFC 0003, "Removing a
//! member and rotating the space key", step 3; RFC 0008, "The function",
//! step 5, and "A provisional erasure in a space with one account";
//! Carsten, 2026-12-13, NOC-962): once a person's key is shredded, nobody
//! may recognize that person again. A removal during the 7 days rotates
//! without re-wrapping the provisionally shredded person key, and the relay
//! accepts every change it writes. After a take-back the person is no
//! longer erased, and the next rotation re-wraps the key like any other.
//! After a finalize the key is destroyed, and no rotation re-wraps it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::db::{Db, lock};
use crate::members::{AddMember, MemberId, Role};
use crate::space::Space;
use crate::sync::tests::support::*;
use crate::value::Value;

/// The performer, of the simulated account, who creates the space.
const PERFORMER: Who = 1;
/// A second device of the performer's account, which it removes.
const DEVICE: Who = 2;

/// How far the relay's clock of the finalize test is ahead of the real one.
static RELAY_AHEAD: AtomicU64 = AtomicU64::new(0);

const SEVEN_DAYS: u64 = 7 * 24 * 60 * 60 * 1000;

fn relay_now() -> u64 {
    crate::clock::now_millis() + RELAY_AHEAD.load(Ordering::SeqCst)
}

/// A space of one account, with the device a writer and Anna erased
/// provisionally by the performer's own sign-off: the performer, the
/// space, the device's member id and the shred.
async fn provisional(relay: &LocalRelay) -> (Db, Space, MemberId, crate::ChangeId) {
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
    let id = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    let anna = space.get("projects", id).await.unwrap().unwrap();
    synced(&performer).await;
    let request = performer.erasure_request(&anna).await.unwrap();
    let signed = performer.account().sign_off(&request).await.unwrap();
    let erased = performer.erase(&request, &signed.sign_offs).await.unwrap();
    assert!(erased.shreds[0].provisional, "the space has one account");
    synced(&performer).await;
    (
        performer,
        space,
        MemberId(invitation.key.id()),
        erased.shreds[0].shred,
    )
}

/// Anna's person-key id, and the generations of the records its accepted
/// person-key entries announce, as `db` folds them.
fn anna(db: &Db, space: &Space) -> ([u8; 16], Vec<u64>) {
    let inner = lock(&db.inner);
    let resolved = inner.spaces[&space.id().0].checks.resolved();
    let (id, key) = resolved
        .person_keys()
        .find(|(_, key)| key.shred.is_some())
        .expect("Anna's person key");
    (id, key.records.iter().map(|(g, _)| *g).collect())
}

/// The current generation, as `db` folds it.
fn current(db: &Db, space: &Space) -> u64 {
    lock(&db.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .current_generation()
        .unwrap()
}

/// The generation the relay's record of `id` is wrapped under, if any.
async fn stored(relay: &LocalRelay, space: &Space, id: [u8; 16]) -> Option<u64> {
    let records = relay.person_keys(space.id().0).await;
    records
        .iter()
        .find(|record| record.id.0 == id)
        .map(|record| record.generation)
}

/// Waits until the relay's record of `id` is wrapped under `generation`:
/// syncing puts a re-wrap's record after the relay confirmed its entry, so
/// [`synced`] does not wait for it.
async fn stored_under(relay: &LocalRelay, space: &Space, id: [u8; 16], generation: u64) {
    let start = std::time::Instant::now();
    while stored(relay, space, id).await != Some(generation) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "the relay's record is not under generation {generation} in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_during_the_7_days_rotates_without_the_shredded_key() {
    let relay = LocalRelay::start().await;
    let (performer, space, device, _) = provisional(&relay).await;
    let before = current(&performer, &space);

    space.members().remove(device).await.unwrap();
    let status = synced(&performer).await;

    assert_eq!(status.refused, 0, "{:?}", space.status().current());
    let fresh = current(&performer, &space);
    assert_ne!(fresh, before, "the removal rotated");
    let (id, generations) = anna(&performer, &space);
    assert_eq!(generations, [before], "no re-wrap under the new generation");
    assert_eq!(stored(&relay, &space, id).await, Some(before));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rotation_after_a_take_back_re_wraps_the_key() {
    let relay = LocalRelay::start().await;
    let (performer, space, device, shred) = provisional(&relay).await;
    space.erasures().take_back(shred).await.unwrap();
    synced(&performer).await;

    space.members().remove(device).await.unwrap();
    let status = synced(&performer).await;

    assert_eq!(status.refused, 0, "{:?}", space.status().current());
    let fresh = current(&performer, &space);
    let (id, generations) = anna(&performer, &space);
    assert!(generations.contains(&fresh), "{generations:?}");
    stored_under(&relay, &space, id, fresh).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rotation_after_a_finalize_leaves_the_destroyed_key_out() {
    let relay = LocalRelay::start_with_clock(relay_now).await;
    let (performer, space, device, _) = provisional(&relay).await;
    let (id, generations) = anna(&performer, &space);
    RELAY_AHEAD.store(SEVEN_DAYS, Ordering::SeqCst);
    crate::sync::set_finalize_after(&performer, Duration::ZERO, Duration::from_millis(200));
    eventually("the relay takes the finalize", || {
        let inner = lock(&performer.inner);
        let resolved = inner.spaces[&space.id().0].checks.resolved();
        let destroyed = resolved.person_key(id).is_some_and(|key| key.destroyed());
        drop(inner);
        destroyed && performer.sync().current().unconfirmed == 0
    })
    .await;

    space.members().remove(device).await.unwrap();
    let status = synced(&performer).await;

    assert_eq!(status.refused, 0, "{:?}", space.status().current());
    assert_eq!(anna(&performer, &space).1, generations, "no re-wrap");
    assert_eq!(stored(&relay, &space, id).await, None, "the record is gone");
}

/// The take-back re-wraps the key under the current generation in its own
/// batch, so a key a rotation during the 7 days left out is current again
/// without any further rotation (NOC-962).
#[tokio::test(flavor = "multi_thread")]
async fn a_take_back_re_wraps_the_key_a_rotation_in_the_7_days_left_out() {
    let relay = LocalRelay::start().await;
    let (performer, space, device, shred) = provisional(&relay).await;
    space.members().remove(device).await.unwrap();
    synced(&performer).await;
    let fresh = current(&performer, &space);

    space.erasures().take_back(shred).await.unwrap();
    let status = synced(&performer).await;

    assert_eq!(status.refused, 0, "{:?}", space.status().current());
    assert_eq!(current(&performer, &space), fresh, "no other rotation");
    let (id, generations) = anna(&performer, &space);
    assert!(generations.contains(&fresh), "{generations:?}");
    stored_under(&relay, &space, id, fresh).await;
}
