//! Reconnecting sooner after an outage (RFC 0007, "Island mode"; Carsten,
//! 2026-12-02, NOC-757): a database a page opened, in a browser or a
//! Tauri app, waits at most 5 s between two attempts; one an agent or the
//! MCP host opened keeps waiting up to a few minutes. When the network
//! returns, the wait ends after 0–1 s of jitter and the backoff starts
//! over.

use std::time::{Duration, Instant};

use super::fake::{FakeRelay, Trouble};
use super::support::*;
use crate::db::{Db, OpenOptions};

const ME: Who = 1;

/// The database of `ME` with a space of its own, syncing with `relay`,
/// opened by a page when `page` holds.
async fn open_by(relay: &FakeRelay, page: bool) -> Db {
    let mut options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    options.page = page;
    let db = Db::open_as(options, [ME; 32], [ME ^ 0x80; 32], account())
        .await
        .expect("the test lock opens");
    db.spaces().create().await.unwrap();
    db
}

/// When each of the first `n` connections reached `relay`, measured from
/// the first, waiting at most `within`.
async fn connections(relay: &FakeRelay, n: usize, within: Duration) -> Vec<Duration> {
    let start = Instant::now();
    let mut at = Vec::new();
    while at.len() < n {
        assert!(
            start.elapsed() < within,
            "{} connections in {within:?}: {at:?}",
            at.len()
        );
        while at.len() < relay.connections().min(n) {
            at.push(start.elapsed());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    at
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_waits_at_most_5_s_between_two_attempts() {
    // Each connection is lost without progress, so the wait doubles from
    // 100 ms: the 8th wait would be 6.4 to 12.8 s without the cap.
    let relay = FakeRelay::start(Trouble::Unavailable).await;
    let _db = open_by(&relay, true).await;

    let at = connections(&relay, 9, Duration::from_secs(25)).await;

    let wait = at[8] - at[7];
    assert!(
        wait <= Duration::from_millis(5300),
        "the 8th wait took {wait:?}: {at:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_returning_ends_the_wait_after_at_most_1_s_and_starts_the_backoff_over() {
    // After 8 lost connections, the next wait is 6.4 to 12.8 s.
    let relay = FakeRelay::start(Trouble::Unavailable).await;
    let db = open_by(&relay, false).await;
    connections(&relay, 8, Duration::from_secs(20)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    // The wait after the network returned is 0 to 1 s, and the next one,
    // with the backoff started over, 50 to 100 ms. Without either, the
    // 8th wait of 6.4 to 12.8 s would go on, of which at most about
    // 300 ms have passed: at least 6.1 s more. A bound of 3 s tells the
    // two apart, also on a busy machine, which can delay an attempt by
    // most of a second (NOC-1096).
    let returned = Instant::now();
    db.sync().network_returned();
    connections(&relay, 9, Duration::from_secs(20)).await;
    let took = returned.elapsed();
    assert!(took <= Duration::from_secs(3), "reconnected after {took:?}");

    // The backoff starts over: the next wait is the first one again.
    let again = Instant::now();
    connections(&relay, 10, Duration::from_secs(20)).await;
    let took = again.elapsed();
    assert!(
        took <= Duration::from_secs(3),
        "the next attempt after {took:?}"
    );
}
