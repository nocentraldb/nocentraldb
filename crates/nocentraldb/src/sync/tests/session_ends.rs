//! A session that ends because of the relay, the connection or the local
//! database writes one line to stderr that names where it ended and why,
//! with no content, even when the sync status shows no error (NOC-1060).
//! The test build keeps the lines of each database.

use super::fake::{FakeRelay, Trouble};
use super::support::*;
use crate::Db;
use crate::db::lock;

const ME: Who = 1;

fn ends(db: &Db) -> Vec<String> {
    lock(&db.inner)
        .sync
        .as_ref()
        .map(|sync| sync.ends.clone())
        .unwrap_or_default()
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
    assert_eq!(
        line,
        "nocentraldb sync: session ended at push: refused with unavailable"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_answer_names_the_code_and_the_wait() {
    let line = first_end(Trouble::RateLimited(1)).await;
    assert_eq!(
        line,
        "nocentraldb sync: session ended at answer: rate_limited, retry after 1 s"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pull_that_does_not_move_the_cursor_names_its_positions() {
    let line = first_end(Trouble::NoProgress).await;
    assert_eq!(
        line,
        "nocentraldb sync: session ended at pull: the page did not move the cursor (after 0, head 5)"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_too_large_to_read_names_the_connection_error() {
    let line = first_end(Trouble::Huge).await;
    assert!(
        line.starts_with("nocentraldb sync: session ended at recv: ") && line.contains("too long"),
        "{line}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_never_answered_names_the_request() {
    let line = first_end(Trouble::Silent).await;
    assert!(
        line.starts_with("nocentraldb sync: session ended at answer to request ")
            && line.ends_with(": none within the answer bound"),
        "{line}"
    );
}
