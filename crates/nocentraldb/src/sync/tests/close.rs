//! Dropping the last handle of a database that syncs closes it before the
//! drop returns (NOC-889): the sync thread stops, and the SQLite file is
//! closed, so a reopen of the same directory at once finds it free. A
//! database whose sync thread still held it after the drop failed the
//! reopen's first write with "database is locked".

use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Wake, Waker};

use futures_core::Stream;

use super::reopen::open_at;
use super::support::*;
use crate::db::DATABASE_FILE;
use crate::sync::SyncStatus;
use crate::sync::look_again::LOOK_AGAIN;
use crate::value::Value;

/// How many times the test drops and reopens the database.
const ROUNDS: usize = 20;

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_database_is_closed_when_the_drop_returns() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let wal = dir.0.join("data").join(format!("{DATABASE_FILE}-wal"));
    for round in 0..ROUNDS {
        let db = open_at(&dir, &relay.url()).await;
        let space = db.spaces().create().await.expect("a space");
        space
            .write(|tx| {
                tx.create("tasks", [("title", Value::from("written, then dropped"))])?;
                Ok(())
            })
            .await
            .unwrap_or_else(|error| panic!("round {round}: the write failed: {error}"));
        // The sync thread is busy pushing the write when the app drops
        // the database.
        drop((space, db));
        // The last connection to close removes the write-ahead log.
        assert!(
            !wal.exists(),
            "round {round}: the database is still open after its drop"
        );
    }
}

/// The sync status's stream, boxed.
type Statuses = Box<dyn Stream<Item = SyncStatus> + Send + Unpin>;

/// Drops the database and its stream when woken, and records the thread
/// that woke it and that the drop returned.
struct DropOnWake {
    held: Mutex<Option<(crate::Db, Statuses)>>,
    dropped_on: Mutex<Option<String>>,
}

impl Wake for DropOnWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let held = self.held.lock().unwrap().take();
        if held.is_some() {
            drop(held);
            let thread = std::thread::current().name().unwrap_or("").to_string();
            *self.dropped_on.lock().unwrap() = Some(thread);
        }
    }
}

/// The last handle may be dropped on the sync thread itself, here in a
/// waker of the sync status it wakes: the drop cannot wait for that
/// thread to end, and returns. The test follows the sync status without
/// the look-again thread (NOC-921), whose timer would otherwise wake the
/// waker as well and drop the database there (NOC-972).
#[tokio::test(flavor = "multi_thread")]
async fn the_last_handle_dropped_on_the_sync_thread_does_not_wait_for_it() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let db = open_at(&dir, &relay.url()).await;
    synced(&db).await;
    let mut stream: Statuses =
        Box::new(crate::sync::status::follow(&db.inner, crate::sync::status));
    let waker = Arc::new(DropOnWake {
        held: Mutex::new(None),
        dropped_on: Mutex::new(None),
    });
    // The first poll yields the status at once.
    let first = Pin::new(&mut stream).poll_next(&mut Context::from_waker(Waker::noop()));
    assert!(first.is_ready());
    let pending =
        Pin::new(&mut stream).poll_next(&mut Context::from_waker(&Waker::from(waker.clone())));
    assert!(pending.is_pending());
    let state = Arc::clone(&db.inner);
    *waker.held.lock().unwrap() = Some((db, stream));
    // The sync thread tells the followers under the database's lock, so
    // while the test holds it, only another thread could wake the waker,
    // such as the look-again thread on its timer: none may.
    let holding = crate::db::lock(&state);
    std::thread::sleep(LOOK_AGAIN * 2);
    drop(holding);
    drop(state);

    // The sync thread notices the cut and tells the followers.
    relay.proxy.cut();
    eventually("the drop returned", || {
        waker.dropped_on.lock().unwrap().is_some()
    })
    .await;
    assert_eq!(
        waker.dropped_on.lock().unwrap().as_deref(),
        Some("nocentraldb-sync")
    );
}

/// The handles stay unwind safe, as they were before the handles shared
/// a stop of the sync thread: an app may hold them across
/// `catch_unwind`.
#[test]
fn the_handles_stay_unwind_safe() {
    fn unwind_safe<T: std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
    unwind_safe::<crate::Db>();
    unwind_safe::<crate::Space>();
}
