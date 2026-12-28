//! A new device's second pairing request or wait replaces its first
//! (owner, 2026-12-28, NOC-1049; RFC 0019, "What the relay checks"): a
//! process that ended left its request or wait open, and the same
//! database, opened again, asks again at once. The account's device sees a
//! replaced request close with the reason "replaced"; a replaced wait it
//! never saw. The new request or wait pairs as any other.

use std::time::Duration;

use super::pairing_challenge::{laptop_at, posted, requests, shown};
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::pairing::PairKind;

/// The new device's database at `dir`, waiting to be paired: every open
/// at `dir` is the same member.
async fn phone_at(dir: &TempDir, url: &str) -> Db {
    let options = OpenOptions::new(LOCK)
        .path(dir.0.join("data"))
        .key_file(dir.0.join("member.key"))
        .relay(url)
        .pairing();
    Db::open(options).await.expect("the test lock opens")
}

/// The wait of `db` for the account `identity`, once the relay serves its
/// mailbox.
async fn waited(db: &Db, identity: &str) -> crate::PairingWait {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match db.account().wait_for_pairing(identity).await {
                Ok(wait) => return wait,
                Err(error) if error.code() == ErrorCode::UnknownMailbox => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error) => panic!("{error:?}"),
            }
        }
    })
    .await
    .expect("the mailbox is served in time")
}

/// The laptop scans the invitation of `phone` and answers its wait, which
/// completes.
async fn scanned(laptop: &Db, phone: &Db, wait: &crate::PairingWait) {
    let invitation = now(phone.invitation());
    laptop
        .account()
        .pair_through_relay(PairKind::Device, &invitation)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), wait.completed())
        .await
        .expect("completed in time")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_request_of_the_same_database_replaces_the_first() {
    let relay = LocalRelay::server(None).await;
    let options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    let laptop = laptop_at(options, true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();

    let dir = TempDir::new();
    let ended = phone_at(&dir, &relay.url()).await;
    let first_request = posted(&ended, &identity).await;
    let first = requests(&mut followed, 1).await.remove(0);
    // The process ends with its request open: nothing withdraws it.
    drop(first_request);
    drop(ended);
    tokio::time::sleep(Duration::from_millis(5)).await;

    let phone = phone_at(&dir, &relay.url()).await;
    let request = phone.account().request_pairing(&identity).await.unwrap();
    let second = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let list = requests(&mut followed, 1).await;
            if list[0].until() != first.until() {
                return list.into_iter().next().unwrap();
            }
        }
    })
    .await
    .expect("the second in time");
    assert_eq!(second.member_id(), first.member_id());

    let replaced = first.challenge().await.unwrap_err();
    assert_eq!(replaced.code(), ErrorCode::PairingExpired, "{replaced:?}");
    assert_eq!(replaced.reason(), Some("replaced"));

    second.challenge().await.unwrap();
    let words = shown(&request).await;
    second.accept(words).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_replaces_a_wait_left_open() {
    let relay = LocalRelay::server(None).await;
    let options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    let laptop = laptop_at(options, true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();

    let dir = TempDir::new();
    let ended = phone_at(&dir, &relay.url()).await;
    drop(waited(&ended, &identity).await);
    drop(ended);
    tokio::time::sleep(Duration::from_millis(5)).await;

    let phone = phone_at(&dir, &relay.url()).await;
    let request = phone.account().request_pairing(&identity).await.unwrap();
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    chosen.accept(words).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_replaces_a_request_left_open() {
    let relay = LocalRelay::server(None).await;
    let options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    let laptop = laptop_at(options, true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();

    let dir = TempDir::new();
    let ended = phone_at(&dir, &relay.url()).await;
    drop(posted(&ended, &identity).await);
    let first = requests(&mut followed, 1).await.remove(0);
    drop(ended);
    tokio::time::sleep(Duration::from_millis(5)).await;

    let phone = phone_at(&dir, &relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    requests(&mut followed, 0).await;
    let replaced = first.challenge().await.unwrap_err();
    assert_eq!(replaced.code(), ErrorCode::PairingExpired, "{replaced:?}");
    assert_eq!(replaced.reason(), Some("replaced"));

    scanned(&laptop, &phone, &wait).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_replaces_a_wait_left_open() {
    let relay = LocalRelay::server(None).await;
    let options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    let laptop = laptop_at(options, true).await;
    let identity = laptop.account().identity().unwrap();

    let dir = TempDir::new();
    let ended = phone_at(&dir, &relay.url()).await;
    drop(waited(&ended, &identity).await);
    drop(ended);
    tokio::time::sleep(Duration::from_millis(5)).await;

    let phone = phone_at(&dir, &relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    scanned(&laptop, &phone, &wait).await;
}
