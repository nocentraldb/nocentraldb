//! The cache limit of a browser (RFC 0022, "Large files in a browser";
//! RFC 0009, "The cache limit in a browser"; NOC-1084): a database opened
//! with a limit refuses to `keep` a stored file above it with
//! `NotCacheable`, and under `FilePolicy::All` skips such a file and loads
//! the others. The limit is the browser's; here it is set natively, as
//! the bridge sets it in a browser.

use std::time::Duration;

use super::stored_files::{A, B, add, lock, parts_relay, received, share};
use super::support::*;
use crate::value::Value;
use crate::{Db, ErrorCode, File, FilePolicy, FileState};

/// B's database, with a cache limit of `limit` bytes.
async fn open_with_limit(relay: &LocalRelay, limit: u64, files: FilePolicy) -> Db {
    let mut options = crate::OpenOptions::new(&lock())
        .in_memory()
        .relay(&relay.url())
        .files(files);
    options.file_cache_limit = Some(limit);
    Db::open_as(options, [B; 32], [B ^ 0x80; 32], account())
        .await
        .expect("the test lock opens")
}

/// A writes a task with a file of `len` bytes into `space`; B's copy of
/// the file once B received the task.
async fn written(space: &crate::Space, b: &Db, len: usize) -> File {
    let file = add(space, len);
    let task = now(space.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(b, space.id(), task)).await;
    now(now(b.spaces().get(space.id())).unwrap().get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn keep_refuses_a_file_above_the_cache_limit_and_loads_one_below_it() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with_limit(&relay, 50_000, FilePolicy::OnDemand).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let large = written(&space, &b, 100_000).await;
    let small = written(&space, &b, 10_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();

    let refused = theirs.files().keep(&large).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotCacheable);
    assert_eq!(now(theirs.files().open(&large)).unwrap(), FileState::Remote);

    tokio::time::timeout(Duration::from_secs(20), theirs.files().keep(&small))
        .await
        .expect("the file below the limit loads in time")
        .unwrap();
    assert_eq!(now(theirs.files().open(&small)).unwrap(), FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_that_keeps_every_file_skips_those_above_its_cache_limit() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with_limit(&relay, 50_000, FilePolicy::All).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let large = written(&space, &b, 100_000).await;
    let small = written(&space, &b, 10_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();

    // The file below the limit, written after the one above it, is loaded:
    // the one above it had its chance first.
    eventually("B loads the file below the limit", || {
        now(theirs.files().open(&small)).unwrap() == FileState::Here
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(now(theirs.files().open(&large)).unwrap(), FileState::Remote);
    assert!(now(b.files().local_size()).unwrap() < 50_000);
}
