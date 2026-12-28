//! An import written offline into several spaces, with inline previews up
//! to 256 KiB, then synced on the first connection (NOC-1060): the device
//! connects, pushes every change, and the relay confirms them, without a
//! session that ends before the push. `NOC1060_CHANGES` sets the number
//! of changes (default 1,000); `NCDB_TEST_RELAY=lambda` runs it against
//! the relay's Lambda handler.

use std::time::{Duration, Instant};

use super::support::*;
use crate::sync::Connection;
use crate::value::Value;
use crate::{Db, InlineFile};

const A: Who = 1;

/// The spaces the import writes into, as on the reported device.
const SPACES: usize = 5;

/// The test model with `tasks.preview`, an inline file.
fn lock() -> String {
    let lock = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""preview""#));
    lock
}

fn changes() -> usize {
    std::env::var("NOC1060_CHANGES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1_000)
}

/// A preview of `size` bytes that does not compress.
fn preview(i: usize, size: usize) -> InlineFile {
    let bytes: Vec<u8> = (0..size).map(|j| ((j * 31 + i * 17) % 251) as u8).collect();
    InlineFile::new(bytes, "image/webp")
        .unwrap()
        .name("note.webp")
}

/// Writes `n` changes round-robin into `SPACES` new spaces; every tenth
/// carries a preview, of sizes from 1 KiB up to 256 KiB.
fn import(db: &Db, n: usize) {
    let spaces: Vec<_> = (0..SPACES)
        .map(|_| now(db.spaces().create()).unwrap())
        .collect();
    let sizes = [1024, 8 * 1024, 21 * 1024, 30 * 1024, 100 * 1024, 256 * 1024];
    for i in 0..n {
        let space = &spaces[i % SPACES];
        let title = format!("note {i}");
        if i % 10 == 0 {
            let file = preview(i, sizes[(i / 10) % sizes.len()]);
            now(space.create(
                "tasks",
                [
                    ("title", Value::from(title.as_str())),
                    ("preview", Value::from(file)),
                ],
            ))
            .unwrap();
        } else {
            now(space.create("tasks", [("title", Value::from(title.as_str()))])).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_written_offline_into_five_spaces_syncs_on_the_next_connection() {
    let relay = LocalRelay::start().await;
    relay.proxy.cut();
    let db = open_with(A, &relay.url(), &lock()).await;
    let n = changes();
    let started = Instant::now();
    import(&db, n);
    eprintln!("wrote {n} changes in {:?}", started.elapsed());
    let before = db.sync().current();
    eprintln!("before: {before:?}");
    assert!(before.unconfirmed as usize >= n);

    relay.proxy.restore();
    let started = Instant::now();
    let mut attempts = 0;
    let mut connected = 0;
    let mut last = db.sync().current().connection;
    let wait = Duration::from_secs(
        std::env::var("NOC1060_WAIT")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(120),
    );
    let status = loop {
        let status = db.sync().current();
        if status.connection != last {
            match status.connection {
                Connection::Connecting => attempts += 1,
                Connection::Connected => connected += 1,
                _ => {}
            }
            eprintln!(
                "{:>6} ms {:?} unconfirmed={} refused={} error={:?}",
                started.elapsed().as_millis(),
                status.connection,
                status.unconfirmed,
                status.refused,
                status.error
            );
            last = status.connection;
        }
        if status.connection == Connection::Connected && status.unconfirmed == 0 {
            break status;
        }
        if started.elapsed() > wait {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    eprintln!(
        "after {:?}: {attempts} attempts, {connected} connected: {status:?}",
        started.elapsed()
    );
    assert_eq!(
        status.unconfirmed, 0,
        "{status:?} after {attempts} attempts"
    );
    assert_eq!(status.refused, 0);
}
