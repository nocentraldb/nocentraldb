//! What every handle the app holds of an open database shares: [`Db`],
//! [`Space`](crate::Space), a subscription's stream and the others. When
//! the app drops the last of them, the database closes before that drop
//! returns (NOC-889): the sync thread stops and lets go of it first, so
//! the dropping thread drops the database's state, and SQLite closes its
//! file there. A reopen of the same directory right after finds the file
//! free.
//!
//! The background work holds only a weak reference to the state and takes
//! a strong one for each step. Without the stop, the step running when the
//! app let go was the last owner, and the database closed on the sync
//! thread some milliseconds after the app's drop returned.
//!
//! The drop does not wait when it runs on the sync thread itself, for
//! example in a waker the sync thread wakes: the sync thread then closes
//! the database once its step ends.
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
    /// Stops the sync thread, once one runs. A mutex, not a `OnceLock`,
    /// keeps the handles `UnwindSafe` and `RefUnwindSafe` whatever it
    /// holds.
    #[cfg(not(target_arch = "wasm32"))]
    sync: Mutex<Option<Stop>>,
}

impl Open {
    /// A handle to the database `inner`.
    pub(crate) fn new(inner: Inner) -> Shared {
        Arc::new(Open {
            inner: Arc::new(Mutex::new(inner)),
            #[cfg(not(target_arch = "wasm32"))]
            sync: Mutex::new(None),
        })
    }

    /// Keeps `stop`, which the last handle's drop runs.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn stops_with(&self, stop: Stop) {
        *self
            .sync
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(stop);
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
            let sync = self.sync.get_mut();
            let stop = sync.unwrap_or_else(|poisoned| poisoned.into_inner()).take();
            if let Some(stop) = stop {
                stop.run();
            }
        }
        // `inner` is dropped after this: with the sync thread gone, this
        // is its last owner, so the database closes here.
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
    fn run(self) {
        let Stop { stop, thread } = self;
        drop(stop);
        // A thread cannot wait for itself to end.
        if thread.thread().id() != std::thread::current().id() {
            let _ = thread.join();
        }
    }
}
