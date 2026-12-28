//! A new device's second pairing request replaces its first (owner,
//! 2026-12-28, NOC-1049; RFC 0019, "What the relay checks"): a process that
//! ended left its request open, and the same database, opened again, asks
//! again at once. The account's device sees the first close with the
//! reason "replaced" and the second in its place, which it challenges and
//! accepts as any other.

use std::time::Duration;

use super::pairing_challenge::{laptop_at, posted, requests, shown};
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;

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
