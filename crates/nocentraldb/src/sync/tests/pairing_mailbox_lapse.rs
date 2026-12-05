//! What becomes of a request without a scan when nobody answers it in
//! time, and when its answer comes while the new device is offline (RFC
//! 0019, "How long a request lives" and "In the protocol": the relay's
//! clock decides when a request lapses, and a new device that reconnected
//! asks with `pairing-status`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::StreamExt;

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::members::NoticeCode;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;

/// How far the relay's clock is ahead of the real one.
static RELAY_AHEAD: AtomicU64 = AtomicU64::new(0);

fn relay_now() -> u64 {
    crate::clock::now_millis() + RELAY_AHEAD.load(Ordering::SeqCst)
}

/// Eleven minutes: past a request's 10.
const ELEVEN_MINUTES: u64 = 11 * 60 * 1000;

/// A laptop of the account that follows its mailbox, a phone waiting to be
/// paired that asks after its request every `lifetime`, and the phone's
/// request, once the laptop shows it.
async fn asked(
    relay: &LocalRelay,
    lifetime: Duration,
) -> (Db, Db, crate::PairingRequest, impl Drop) {
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = Db::open(
        OpenOptions::new(LOCK)
            .in_memory()
            .relay(&relay.url())
            .pairing(),
    )
    .await
    .unwrap();
    phone.lock().set_pairing_lifetime(lifetime);
    let request = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match phone.account().request_pairing(&identity).await {
                Ok(request) => return request,
                Err(error) if error.code() == ErrorCode::UnknownMailbox => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error) => panic!("{error:?}"),
            }
        }
    })
    .await
    .expect("no mailbox in time");
    tokio::time::timeout(Duration::from_secs(10), async {
        while followed.next().await.unwrap().is_empty() {}
    })
    .await
    .unwrap();
    (laptop, phone, request, Kept(followed))
}

/// Keeps the laptop following while the test runs.
struct Kept<T>(#[allow(dead_code)] T);

impl<T> Drop for Kept<T> {
    fn drop(&mut self) {}
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_nobody_answers_in_time_fails_with_pairing_expired() {
    RELAY_AHEAD.store(0, Ordering::SeqCst);
    let relay = LocalRelay::server(Some(relay_now)).await;
    let (laptop, _phone, request, _kept) = asked(&relay, Duration::from_millis(100)).await;
    RELAY_AHEAD.store(ELEVEN_MINUTES, Ordering::SeqCst);
    let failed = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(failed.code(), ErrorCode::PairingExpired);
    eventually("the laptop no longer shows it", || {
        laptop
            .account()
            .pairing_requests()
            .unwrap()
            .current()
            .is_empty()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_still_open_by_the_relays_clock_keeps_waiting() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _phone, request, _kept) = asked(&relay, Duration::from_millis(50)).await;
    let completed = request.completed();
    tokio::pin!(completed);
    // The phone's own time is over, but the relay holds the request open:
    // the phone keeps asking.
    assert!(
        tokio::time::timeout(Duration::from_millis(400), &mut completed)
            .await
            .is_err()
    );
    let shown = laptop.account().pairing_requests().unwrap().current();
    shown[0].decline().await.unwrap();
    let failed = tokio::time::timeout(Duration::from_secs(10), completed)
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(failed.code(), ErrorCode::PairingDeclined);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_sent_while_the_new_device_is_offline_reaches_it_once_it_reconnects() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, request, _kept) = asked(&relay, Duration::from_secs(600)).await;
    phone.sync().pause().await;
    let shown = laptop.account().pairing_requests().unwrap().current();
    let [first, second] = shown[0].challenge();
    let words = request.fingerprint_words();
    shown[0]
        .accept([words[first - 1], words[second - 1]])
        .await
        .unwrap();
    phone.sync().resume().await;
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}
