//! The public stream `db.sync().subscribe()` of a database that another
//! handle of the same file syncs (NOC-921): when that handle's push is
//! confirmed, the stream yields the new unconfirmed count soon after,
//! though nothing changed through this handle. The stream is polled on a
//! thread of its own, without a runtime, as an app without tokio polls it.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::{Duration, Instant};

use futures_core::Stream;

use super::beside::{offline, open_at, write};
use super::support::*;
use crate::sync::SyncStatus;

/// Unparks its thread when woken.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// The next item of `stream`, waiting on this thread with no runtime.
fn next<S: Stream + Unpin>(stream: &mut S, waker: &Waker) -> Option<S::Item> {
    let mut cx = Context::from_waker(waker);
    loop {
        match Pin::new(&mut *stream).poll_next(&mut cx) {
            Poll::Ready(item) => return item,
            Poll::Pending => std::thread::park(),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sync_stream_follows_what_another_handle_confirmed() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    synced(&a).await;
    relay.proxy.cut();
    offline(&a).await;
    write(&space, "offline").await;

    let b = open_at(&dir, None).await;
    let mut stream = b.sync().subscribe();
    let (counts, counted) = mpsc::channel::<(u64, Instant)>();
    std::thread::spawn(move || {
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        while let Some(SyncStatus { unconfirmed, .. }) = next(&mut stream, &waker) {
            if counts.send((unconfirmed, Instant::now())).is_err() || unconfirmed == 0 {
                return;
            }
        }
    });
    let (first, _) = counted.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first, 1, "the stream starts from the log");

    relay.proxy.restore();
    synced(&a).await;
    let confirmed = Instant::now();
    let came = loop {
        match counted.recv_timeout(Duration::from_secs(10)) {
            Ok((0, came)) => break came,
            Ok(_) => continue,
            Err(error) => panic!("the stream yielded no 0 unconfirmed: {error}"),
        }
    };
    assert!(
        came.saturating_duration_since(confirmed) < Duration::from_secs(2),
        "the stream yielded 0 unconfirmed {:?} after the confirmation",
        came.saturating_duration_since(confirmed)
    );
    drop(b);
}
