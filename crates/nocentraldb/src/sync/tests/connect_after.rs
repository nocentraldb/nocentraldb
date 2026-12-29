//! A database a hidden page took over waits before its first attempt to
//! reach the relay (NOC-1063): a hidden tab that takes the database over
//! only to answer its calls gives it up again before the wait ends, and
//! so opens no connection. The page becoming visible again, which the SDK
//! reports as the network returning, ends the wait at once, as do a pause
//! and closing the database.

use std::time::{Duration, Instant};

use super::fake::{FakeRelay, Trouble};
use super::support::*;
use crate::db::{Db, OpenOptions};

const ME: Who = 1;

/// The database of `ME` with a space of its own, syncing with `relay`,
/// opened by a page that waits `after` before its first attempt.
async fn open_after(relay: &FakeRelay, after: Duration) -> Db {
    let mut options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    options.page = true;
    options.connect_after = Some(after);
    let db = Db::open_as(options, [ME; 32], [ME ^ 0x80; 32], account())
        .await
        .expect("the test lock opens");
    db.spaces().create().await.unwrap();
    db
}

/// Waits until `relay` saw a connection, at most `within`; how long it took.
async fn first_connection(relay: &FakeRelay, within: Duration) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < within {
        if relay.connections() > 0 {
            return Some(start.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_attempt_waits_connect_after() {
    let relay = FakeRelay::start(Trouble::Unavailable).await;
    let opened = Instant::now();
    let _db = open_after(&relay, Duration::from_secs(2)).await;

    let at = first_connection(&relay, Duration::from_secs(5))
        .await
        .expect("it connects after the wait");
    let since = opened.elapsed();
    assert!(
        since >= Duration::from_millis(1900),
        "it connected after {since:?} ({at:?} into the watch)"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_returning_ends_the_wait_at_once() {
    let relay = FakeRelay::start(Trouble::Unavailable).await;
    let db = open_after(&relay, Duration::from_secs(30)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(relay.connections(), 0, "it waits");

    db.sync().network_returned();
    let took = first_connection(&relay, Duration::from_secs(5))
        .await
        .expect("it connects once the network returned");
    assert!(
        took <= Duration::from_millis(500),
        "it connected after {took:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_closed_during_the_wait_never_connects() {
    let relay = FakeRelay::start(Trouble::Unavailable).await;
    let db = open_after(&relay, Duration::from_secs(1)).await;
    drop(db);

    assert_eq!(first_connection(&relay, Duration::from_secs(2)).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_connect_after_the_first_attempt_is_at_once() {
    let relay = FakeRelay::start(Trouble::Unavailable).await;
    let mut options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    options.page = true;
    let _db = Db::open_as(options, [ME; 32], [ME ^ 0x80; 32], account())
        .await
        .expect("the test lock opens");

    let took = first_connection(&relay, Duration::from_secs(5))
        .await
        .expect("it connects");
    assert!(
        took <= Duration::from_millis(500),
        "it connected after {took:?}"
    );
}
