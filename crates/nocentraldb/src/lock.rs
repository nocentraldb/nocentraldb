//! The lock of a database's state, and the count of the threads that wait
//! for one. std's mutex is not fair: a thread that lets go of the lock and
//! takes it again at once almost always gets it before a waiting thread
//! wakes. The rebuild of the view folds a page at a time and asks
//! [`waiting`] between two pages, so that a waiting read, write or sync
//! takes the lock there and does not wait for the whole rebuild (NOC-895).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

use crate::db::Inner;

/// How many threads of this process wait for the lock of a database. One
/// count for every database: a thread waiting for another database's lock
/// makes a rebuild rest too, for at most its bound.
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// The database's state. A panic while it was held leaves it as the last
/// SQLite transaction left it, so the lock is taken back. A thread that
/// has to wait for the lock counts in [`WAITING`] while it waits.
pub(crate) fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    match inner.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            WAITING.fetch_add(1, Ordering::SeqCst);
            let guard = inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            WAITING.fetch_sub(1, Ordering::SeqCst);
            guard
        }
    }
}

/// Whether a thread waits for the lock of a database.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn waiting() -> bool {
    WAITING.load(Ordering::SeqCst) > 0
}
