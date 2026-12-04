//! Pairing with one scan, the answer through the account's pairing mailbox
//! (RFC 0019, "One scan, the answer through the mailbox" and "In the
//! SDK"): the new device waits for an answer from the account the app
//! named, a device of the account scans its invitation, pairs it and sends
//! the answer through the relay, sealed to the new device.

use std::time::Duration;

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::members::NoticeCode;
use crate::pairing::PairKind;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;

/// A new database waiting to be paired, syncing with the relay at `url`.
async fn waiting(url: &str) -> Db {
    Db::open(OpenOptions::new(LOCK).in_memory().relay(url).pairing())
        .await
        .expect("the test lock opens")
}

/// The laptop with an app space, which the relay holds, so that it serves
/// the account's mailbox.
async fn laptop(relay: &LocalRelay) -> (Db, crate::Space) {
    let laptop = open(LAPTOP, &relay.url()).await;
    let project = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    (laptop, project)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_with_one_scan_and_the_answer_through_the_relay() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();

    let phone = waiting(&relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    assert!(wait.until().as_millis() > crate::clock::now_millis() as i64);
    let scanned = now(phone.invitation());

    let paired = laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap();
    let added: Vec<_> = paired.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, [project.id()]);
    assert!(paired.ask_admins.is_empty());

    let notices = tokio::time::timeout(Duration::from_secs(10), wait.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
    assert_eq!(phone.account().identity(), Some(identity));
}
