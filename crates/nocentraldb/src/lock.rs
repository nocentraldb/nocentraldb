//! The lock of a database's state, and the count of the threads that wait
//! for one. std's mutex is not fair: a thread that lets go of the lock and
//! takes it again at once almost always gets it before a waiting thread
//! wakes. The rebuild of the view folds a page at a time and asks
//! [`waiting`] between two pages, so that a waiting read, write or sync
//! takes the lock there and does not wait for the whole rebuild (NOC-895).
//!
//! Taking the state reads what another handle of the database committed
//! (`crate::elsewhere`; NOC-1080). Letting go of it commits nothing: a
//! write commits before it answers.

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
pub(crate) fn lock(inner: &Mutex<Inner>) -> Guard<'_> {
    let mut guard = match inner.try_lock() {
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
    };
    crate::elsewhere::catch_up(&mut guard);
    Guard(guard)
}

/// The database's state, taken by [`lock`]: it reads what another handle
/// of the database committed when taken. When it goes, a batch an
/// operation left open, by an early return or a panic, is rolled back
/// (NOC-1080).
pub(crate) struct Guard<'a>(MutexGuard<'a, Inner>);

impl std::ops::Deref for Guard<'_> {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl std::ops::DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.0
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        crate::elsewhere::release(&mut self.0);
    }
}

/// Whether a thread waits for the lock of a database.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn waiting() -> bool {
    WAITING.load(Ordering::SeqCst) > 0
}
