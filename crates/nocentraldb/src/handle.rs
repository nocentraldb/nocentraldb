//! What every handle the app holds of an open database shares: [`Db`],
//! [`Space`](crate::Space), a subscription's stream and the others. When
//! the app drops the last of them, the database closes before that drop
//! returns (NOC-889, NOC-893): the threads that work on it, the sync
//! thread and a running rebuild of the view, stop and let go of it first,
//! so the dropping thread drops the database's state, and SQLite closes its
//! file there. A reopen of the same directory right after finds the file
//! free.
//!
//! The background work holds only a weak reference to the state and takes
//! a strong one for each step. Without the stop, the step running when the
//! app let go was the last owner, and the database closed on that thread
//! some milliseconds after the app's drop returned.
//!
//! The drop does not wait when it runs on one of those threads, for
//! example in a waker the sync thread wakes while it holds the database:
//! it tells every thread to stop, and the last of them to let go of the
//! database closes it once its step ends. Waiting there could wait forever
//! for the rebuild thread, which may wait for the database the sync thread
//! holds.
//!
//! [`Db`]: crate::Db

use std::ops::Deref;
use std::sync::{Arc, Mutex};

use crate::db::Inner;

/// A handle of the app to an open database.
pub(crate) type Shared = Arc<Open>;

/// An open database, as the app's handles share it.
pub(crate) struct Open {
    inner: Arc<Mutex<Inner>>,
    /// Stops the threads that work on the database: the sync thread and
    /// the rebuild thread, while they run. A mutex keeps the handles
    /// `UnwindSafe` and `RefUnwindSafe` whatever it holds.
    #[cfg(not(target_arch = "wasm32"))]
    threads: Mutex<Vec<Stop>>,
}

impl Open {
    /// A handle to the database `inner`.
    pub(crate) fn new(inner: Inner) -> Shared {
        Arc::new(Open {
            inner: Arc::new(Mutex::new(inner)),
            #[cfg(not(target_arch = "wasm32"))]
            threads: Mutex::new(Vec::new()),
        })
    }

    /// Keeps `stop`, which the last handle's drop runs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn stops_with(&self, stop: Stop) {
        self.threads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(stop);
    }
}

impl Deref for Open {
    type Target = Arc<Mutex<Inner>>;

    fn deref(&self) -> &Arc<Mutex<Inner>> {
        &self.inner
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let threads = self.threads.get_mut();
            let threads = std::mem::take(threads.unwrap_or_else(|poisoned| poisoned.into_inner()));
            // A drop on one of these threads may hold the database, which
            // another of them waits for: it tells every thread to stop and
            // waits for none.
            let here = std::thread::current().id();
            let wait = threads.iter().all(|stop| stop.thread.thread().id() != here);
            for stop in threads {
                stop.run(wait);
            }
        }
        // `inner` is dropped after this: with the threads gone, this is its
        // last owner, so the database closes here.
    }
}

/// How the last handle stops a thread that works on the database: it
/// tells the thread to stop, and waits until the thread ended.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Stop {
    /// Dropped to tell the thread to stop.
    pub(crate) stop: tokio::sync::oneshot::Sender<()>,
    pub(crate) thread: std::thread::JoinHandle<()>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Stop {
    /// Tells the thread to stop, and waits until it ended when `wait`.
    fn run(self, wait: bool) {
        let Stop { stop, thread } = self;
        drop(stop);
        if wait {
            let _ = thread.join();
        }
    }
}
