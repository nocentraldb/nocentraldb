//! Following the sync report, and the confirmation of one write (RFC
//! 0009, "Sync and status"). Whatever may change the status, a write, a
//! message of the relay, a change of the connection, a pause, calls
//! [`Notify::notify`] under the database's lock, and every follower checks
//! again what it waits for. A follower registers its waker under the same
//! lock, so no change slips between its check and its wait.

use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

use futures_core::Stream;
use ncdb_core::ids::ChangeId as CoreChangeId;

use super::{SyncReport, SyncStatus, status};
use crate::db::{Inner, lock};
use crate::handle::Shared;
use crate::id::ChangeId;

pub(super) type Slot = Mutex<Option<Waker>>;

/// The followers of the sync status: each one's waker while it waits.
#[derive(Default)]
pub(crate) struct Notify {
    slots: Vec<Weak<Slot>>,
}

impl Notify {
    /// Wakes every follower that waits; it checks again what it waits for.
    pub(crate) fn notify(&self) {
        for slot in &self.slots {
            if let Some(slot) = slot.upgrade()
                && let Some(waker) = slot_lock(&slot).take()
            {
                waker.wake();
            }
        }
    }

    /// A new follower's slot; forgets the slots of dropped followers.
    fn slot(&mut self) -> Arc<Slot> {
        self.slots.retain(|slot| slot.strong_count() > 0);
        let slot = Arc::new(Mutex::new(None));
        self.slots.push(Arc::downgrade(&slot));
        slot
    }
}

pub(super) fn slot_lock(slot: &Slot) -> std::sync::MutexGuard<'_, Option<Waker>> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether two reads of a followed value are the same, so that a follower
/// is not told of the second. A value that holds a reading of the clock,
/// such as a provisional erasure's age, leaves the clock out; a value
/// that changes by itself with the clock would keep its follower busy
/// (NOC-742).
pub(crate) trait Same {
    /// Whether `self` and `other` are the same, but for the passing time.
    fn same(&self, other: &Self) -> bool;
}

/// The sync status holds no reading of the clock.
impl Same for SyncStatus {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// A stream of what `read` reads of the database: at once, and again
/// whenever it is not the [`Same`] as what the stream last yielded.
/// Whatever may change it through this handle calls [`Notify::notify`].
/// A stream that follows the relay's answers counts those that another
/// handle of the same file recorded too, and looks again for them every
/// [`LOOK_AGAIN`](super::look_again::LOOK_AGAIN), since no notify
/// announces them (NOC-921). Dropping the stream stops it.
struct Follow<T, F> {
    inner: Shared,
    slot: Arc<Slot>,
    last: Option<T>,
    read: F,
    answers: bool,
}

impl<T, F> Stream for Follow<T, F>
where
    T: Clone + Same + Unpin,
    F: Fn(&Inner) -> T + Unpin,
{
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        let mut inner = lock(&self.inner);
        if self.answers {
            read_answers_from_elsewhere(&mut inner);
        }
        let now = (self.read)(&inner);
        if self.last.as_ref().is_some_and(|last| last.same(&now)) {
            *slot_lock(&self.slot) = Some(cx.waker().clone());
            return Poll::Pending;
        }
        drop(inner);
        self.last = Some(now.clone());
        Poll::Ready(Some(now))
    }
}

/// Follows what `read` reads of the database `inner`; see [`Follow`].
pub(crate) fn follow<T, F>(inner: &Shared, read: F) -> impl Stream<Item = T> + Unpin + use<T, F>
where
    T: Clone + Same + Unpin,
    F: Fn(&Inner) -> T + Unpin,
{
    let slot = lock(inner).status.slot();
    Follow {
        inner: inner.clone(),
        slot,
        last: None,
        read,
        answers: false,
    }
}

/// Follows what `read` reads of the database `inner`, with the relay's
/// answers that another handle of the same file recorded; see [`Follow`].
fn follow_answers<T, F>(inner: &Shared, read: F) -> impl Stream<Item = T> + Unpin + use<T, F>
where
    T: Clone + Same + Unpin,
    F: Fn(&Inner) -> T + Unpin,
{
    let slot = lock(inner).status.slot();
    super::look_again::register(&slot);
    Follow {
        inner: inner.clone(),
        slot,
        last: None,
        read,
        answers: true,
    }
}

/// What `read` reads of a database, followed without keeping the database
/// open: the bridge's events hold it (NOC-176), and a closed database
/// must not stay open for them. Whatever may change it through this
/// handle calls [`Notify::notify`], as for [`Follow`]. Each read counts
/// the relay's answers that another handle of the same file recorded
/// too (NOC-914), which no notify announces: the bridge's events look
/// again on a timer for those.
#[cfg(any(test, feature = "bridge"))]
pub(crate) struct Watch<T> {
    inner: Weak<crate::handle::Open>,
    slot: Arc<Slot>,
    last: T,
    read: Box<dyn Fn(&Inner) -> T + Send>,
}

#[cfg(test)]
thread_local! {
    /// How often a [`Watch`] read its value on this thread: the guard of
    /// NOC-1105 counts them.
    pub(crate) static WATCH_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn counted() {
    WATCH_READS.with(|reads| reads.set(reads.get() + 1));
}

#[cfg(any(test, feature = "bridge"))]
impl<T: Clone + Same> Watch<T> {
    /// What `read` reads now, when it is not the [`Same`] as what was last
    /// taken; `None` when it is, or the database is gone.
    pub(crate) fn take(&mut self) -> Option<T> {
        let inner = self.inner.upgrade()?;
        let mut inner = lock(&inner);
        read_answers_from_elsewhere(&mut inner);
        #[cfg(test)]
        counted();
        let now = (self.read)(&inner);
        if now.same(&self.last) {
            return None;
        }
        self.last = now.clone();
        Some(now)
    }

    /// Whether what `read` reads is not the [`Same`] as what was last
    /// taken. Wakes
    /// `waker` on the next change, so a caller that registers before it
    /// checks misses none.
    pub(crate) fn changed(&self, waker: &Waker) -> bool {
        let Some(inner) = self.inner.upgrade() else {
            return false;
        };
        let mut inner = lock(&inner);
        read_answers_from_elsewhere(&mut inner);
        *slot_lock(&self.slot) = Some(waker.clone());
        #[cfg(test)]
        counted();
        !(self.read)(&inner).same(&self.last)
    }
}

/// Reads the relay's answers that another handle of the database's file
/// recorded (NOC-913), as [`SyncReport::current`] does. A read that fails
/// keeps the counts the view holds.
fn read_answers_from_elsewhere(inner: &mut Inner) {
    let _ = inner.view.read_answers_from_elsewhere();
}

/// Watches what `read` reads of the database `inner`, from what it reads
/// now, which it returns; see [`Watch`].
#[cfg(any(test, feature = "bridge"))]
pub(crate) fn watch<T: Clone>(
    inner: &Shared,
    read: impl Fn(&Inner) -> T + Send + 'static,
) -> (T, Watch<T>) {
    let mut locked = lock(inner);
    let slot = locked.status.slot();
    let now = read(&locked);
    drop(locked);
    (
        now.clone(),
        Watch {
            inner: Arc::downgrade(inner),
            slot,
            last: now,
            read: Box::new(read),
        },
    )
}

/// Whether the relay recorded a position for the change `id`, in any
/// space the database holds.
fn confirmed_in(inner: &Inner, id: CoreChangeId) -> bool {
    inner
        .spaces
        .keys()
        .any(|space| inner.view.relay_position(*space, id).is_some())
}

#[cfg(any(test, feature = "bridge"))]
impl SyncReport<'_> {
    /// The report now, and a [`Watch`] of it from now on.
    pub(crate) fn watch(&self) -> (SyncStatus, Watch<SyncStatus>) {
        watch(&self.db.inner, status)
    }
}

impl SyncReport<'_> {
    /// Follows the report: the stream yields the status at once, and
    /// again whenever it changes. It counts the relay's answers that
    /// another handle of the same database recorded too, within about
    /// half a second (NOC-921). Dropping the stream stops it.
    pub fn subscribe(&self) -> impl Stream<Item = SyncStatus> + Unpin + use<> {
        follow_answers(&self.db.inner, status)
    }

    /// Whether the relay holds the change `change`: it recorded a
    /// position for it in the relay's current epoch. A change the relay
    /// refused, or that the database does not hold, is not confirmed.
    pub fn is_confirmed(&self, change: ChangeId) -> bool {
        confirmed_in(&self.db.lock(), change.0)
    }

    /// Resolves when the relay records a position for the change
    /// `change`. It may never resolve: the relay can refuse the change, or
    /// never be reached (RFC 0009, "One write, one change").
    pub async fn confirmed(&self, change: ChangeId) {
        let slot = self.db.lock().status.slot();
        std::future::poll_fn(|cx| {
            let inner = self.db.lock();
            if confirmed_in(&inner, change.0) {
                return Poll::Ready(());
            }
            *slot_lock(&slot) = Some(cx.waker().clone());
            Poll::Pending
        })
        .await;
    }
}
