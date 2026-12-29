//! With `NCDB_SYNC_TRACE=1`, each sync loop writes to stderr, under a
//! number of its own in the process, when it starts, connects, is
//! connected, and stops, and a session that ends because of the relay, the
//! connection or the local database names where it ended and why, with no
//! content, even when the sync status shows no error (NOC-1060). The test
//! build keeps the lines of each database, whatever the variable says.

use super::beside::offline;
use super::fake::{FakeRelay, Trouble};
use super::support::*;
use crate::Db;
use crate::db::lock;

const ME: Who = 1;

/// The lines `db`'s loop wrote, without "nocentraldb sync: ".
fn trace(db: &Db) -> Vec<String> {
    lock(&db.inner)
        .sync
        .as_ref()
        .map(|sync| sync.trace.clone())
        .unwrap_or_default()
}

/// The loop's number, and what each line says after it.
fn split(line: &str) -> (u64, &str) {
    let rest = line.strip_prefix("loop ").expect("a line names its loop");
    let (n, what) = rest.split_once(' ').expect("a line says what happened");
    (n.parse().expect("a loop number"), what)
}

/// The session ends `db`'s loop wrote, without the loop's number.
fn ends(db: &Db) -> Vec<String> {
    trace(db)
        .iter()
        .map(|line| split(line).1)
        .filter(|what| what.starts_with("session ended at "))
        .map(str::to_owned)
        .collect()
}

/// The first line a database with a space of its own writes against a
/// relay with `trouble`.
async fn first_end(trouble: Trouble) -> String {
    let relay = FakeRelay::start(trouble).await;
    let db = open(ME, &relay.url()).await;
    db.spaces().create().await.unwrap();
    let mut lines = Vec::new();
    eventually("a session ended", || {
        lines = ends(&db);
        !lines.is_empty()
    })
    .await;
    lines.remove(0)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_push_refused_as_unavailable_names_the_push_and_the_code() {
    let line = first_end(Trouble::Unavailable).await;
    assert_eq!(line, "session ended at push: refused with unavailable");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_answer_names_the_code_and_the_wait() {
    let line = first_end(Trouble::RateLimited(1)).await;
    assert_eq!(
        line,
        "session ended at answer: rate_limited, retry after 1 s"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pull_that_does_not_move_the_cursor_names_its_positions() {
    let line = first_end(Trouble::NoProgress).await;
    assert_eq!(
        line,
        "session ended at pull: the page did not move the cursor (after 0, head 5)"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_fails_names_its_size_and_the_failure_but_not_its_url() {
    let line = first_end(Trouble::RefuseDownloads).await;
    assert_eq!(
        line,
        "session ended at pull: a download of 30000 bytes failed: Status(403)"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_too_large_to_read_names_the_connection_error() {
    let line = first_end(Trouble::Huge).await;
    assert!(
        line.starts_with("session ended at recv: ") && line.contains("too long"),
        "{line}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_never_answered_names_the_request() {
    let line = first_end(Trouble::Silent).await;
    assert!(
        line.starts_with("session ended at answer to request ")
            && line.ends_with(": none within the answer bound"),
        "{line}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_loop_names_itself_as_it_starts_connects_and_is_connected() {
    let relay = LocalRelay::start().await;
    let db = open(ME, &relay.url()).await;
    synced(&db).await;
    let lines = trace(&db);
    let (n, _) = split(&lines[0]);
    let said: Vec<&str> = lines.iter().map(|line| split(line).1).collect();
    assert_eq!(
        &said[..3],
        [
            "started",
            "connect",
            "connected as a device, at a relay epoch it did not know"
        ],
        "{lines:?}"
    );
    assert!(lines.iter().all(|line| split(line).0 == n), "{lines:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn two_databases_sync_in_loops_of_different_numbers() {
    let relay = LocalRelay::start().await;
    let a = open(ME, &relay.url()).await;
    let b = open(2, &relay.url()).await;
    synced(&a).await;
    synced(&b).await;
    let (na, _) = split(&trace(&a)[0]);
    let (nb, _) = split(&trace(&b)[0]);
    assert_ne!(na, nb);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_says_whether_the_relay_epoch_is_the_one_it_knew() {
    let mut relay = LocalRelay::start().await;
    let db = open(ME, &relay.url()).await;
    synced(&db).await;
    let backup = relay.backup();
    relay.proxy.cut();
    offline(&db).await;
    relay.proxy.restore();
    synced(&db).await;
    relay.proxy.cut();
    offline(&db).await;
    relay.restore(backup).await;
    relay.proxy.restore();
    synced(&db).await;
    let connected: Vec<String> = trace(&db)
        .iter()
        .map(|line| split(line).1)
        .filter(|what| what.starts_with("connected as "))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        connected,
        [
            "connected as a device, at a relay epoch it did not know",
            "connected as a device, at the relay epoch it knew",
            "connected as a device, at a relay epoch it did not know",
        ],
    );
}
