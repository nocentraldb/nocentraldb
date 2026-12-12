//! The last handle's drop on one of the threads that work on the database
//! (NOC-893). Such a thread may hold the database while it drops the last
//! handle, for example the sync thread in a waker it wakes, and the other
//! thread may wait for the database meanwhile, as a running rebuild of the
//! view does between pages. The drop then does not wait for either thread.

use std::sync::mpsc;
use std::time::Duration;

use crate::db::Db;
use crate::handle::Stop;
use crate::options::OpenOptions;

const LOCK: &str = include_str!("../tests/model/model.lock.json");

fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the SDK never waits on the device"),
    }
}

/// A thread that keeps running until `release` sends, and its stop.
fn waiting(name: &str, release: mpsc::Receiver<()>) -> Stop {
    let (stop, _stopped) = tokio::sync::oneshot::channel();
    let thread = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = release.recv();
        })
        .unwrap();
    Stop { stop, thread }
}

#[test]
fn the_last_handle_dropped_on_a_working_thread_does_not_wait_for_the_others() {
    let db = now(Db::open(OpenOptions::new(LOCK).in_memory())).expect("the test lock opens");
    // The other thread waits for the database, which the dropping thread
    // gives back only once its drop returned.
    let (release, held) = mpsc::channel();
    db.inner.stops_with(waiting("rebuild", held));
    let (start, started) = mpsc::channel::<Db>();
    let (dropped, returned) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("sync".into())
        .spawn(move || {
            let db = started.recv().unwrap();
            drop(db);
            let _ = dropped.send(());
            let _ = release.send(());
        })
        .unwrap();
    let (stop, _stopped) = tokio::sync::oneshot::channel();
    db.inner.stops_with(Stop { stop, thread });

    start.send(db).unwrap();

    assert!(
        returned.recv_timeout(Duration::from_secs(5)).is_ok(),
        "the drop waits for a thread that waits for it"
    );
}
