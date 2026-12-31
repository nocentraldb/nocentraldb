//! How the list of requests on the account's device behaves (NOC-1033 and
//! NOC-1034, traps of NOC-1030 that are gone; RFC 0019, "In the SDK"): a
//! request is answered through any object that shows it, whichever list
//! gave that object, and a request leaves the list without an `accept`
//! when it closes, also when the new device went away without withdrawing
//! it, as on a reload, and only the relay's sweep closes it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use super::pairing_challenge::{posted, requests, shown, waiting};
use super::support::*;
use crate::error::ErrorCode;
use crate::members::NoticeCode;

/// How far the relay's clock is ahead of the real one.
static AHEAD: AtomicU64 = AtomicU64::new(0);

fn relay_now() -> u64 {
    crate::clock::now_millis() + AHEAD.load(Ordering::SeqCst)
}

/// Eleven minutes: past a request's 10.
const ELEVEN_MINUTES: u64 = 11 * 60 * 1000;

#[tokio::test(flavor = "multi_thread")]
async fn a_request_is_answered_through_any_object_that_shows_it() {
    let relay = LocalRelay::server(None).await;
    let laptop = open(1, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    let identity = laptop.account().identity().unwrap();
    let mut first = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let from_first = requests(&mut first, 1).await.remove(0);
    // A second report and a second subscription give newer objects of the
    // same request.
    let account = laptop.account();
    let report = account.pairing_requests().unwrap();
    let mut second = report.subscribe();
    let from_second = requests(&mut second, 1).await.remove(0);
    let from_current = report.current().remove(0);

    from_first.challenge().await.unwrap();
    let words = shown(&request).await;
    // A wrong pair through a third object counts against the same request.
    let wrong = from_current.accept(["wrong", "words"]).await.unwrap_err();
    assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    from_second.accept(words).await.unwrap();
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_the_new_device_left_behind_leaves_the_list_when_it_lapses() {
    AHEAD.store(0, Ordering::SeqCst);
    let relay = LocalRelay::server(Some(relay_now)).await;
    let laptop = open(1, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    requests(&mut followed, 1).await;
    // The new device goes away without withdrawing, as on a reload.
    drop(request);
    drop(phone);
    AHEAD.store(ELEVEN_MINUTES, Ordering::SeqCst);
    assert!(requests(&mut followed, 0).await.is_empty());
}
