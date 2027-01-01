//! Following the sync report, and the confirmation of one write (RFC
//! 0009, "Sync and status"). Whatever may change the status, a write, a
//! message of the relay, a change of the connection, a pause, calls
//! [`Notify::notify`] under the database's lock, and every follower checks
//! again what it waits for. A follower registers its waker under the same
//! lock, so no change slips between its check and its wait.

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// How often [`Notify::notify`] ran: a [`Watch`] reads its value again
    /// only once it changed, or the file's data version did (NOC-1105).
    /// Shared, so that a watch reads it without the database's lock,
    /// whose catch-up reads SQLite (NOC-1080).
    notified: Arc<AtomicU64>,
}

impl Notify {
    /// Wakes every follower that waits; it checks again what it waits for.
    /// The count goes up before any waker is taken: a watch that registers
    /// its waker and then reads the count either is woken or sees it.
    pub(crate) fn notify(&self) {
        self.notified.fetch_add(1, Ordering::SeqCst);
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
/// again on a timer for those. Given the file's data version, read once
/// for every watch of a take ([`Watch::data_version`]), a watch reads
/// its value again only when a notify ran since its last read or the
/// data version changed, so that a call that changes nothing costs no
/// read per followed space (NOC-1105).
#[cfg(any(test, feature = "bridge"))]
pub(crate) struct Watch<T> {
    inner: Weak<crate::handle::Open>,
    slot: Arc<Slot>,
    last: T,
    read: Box<dyn Fn(&Inner) -> T + Send>,
    /// The database's notify count ([`Notify`]).
    notified: Arc<AtomicU64>,
    /// The notify count and the data version of the last read.
    seen: Option<(u64, i64)>,
}

#[cfg(test)]
thread_local! {
    /// How often a [`Watch`] read its value on this thread: the guard of
    /// NOC-1105 counts them.
    pub(crate) static WATCH_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "bridge"))]
impl<T: Clone + Same> Watch<T> {
    /// What `read` reads now, when it is not the [`Same`] as what was last
    /// taken; `None` when it is, or the database is gone.
    pub(crate) fn take(&mut self) -> Option<T> {
        self.take_at(None)
    }

    /// As [`Watch::take`], with the data version `version` read for this
    /// take: `None` without a read when no notify ran since the last read
    /// and the version is the same. Without a version it reads the
    /// relay's answers from elsewhere itself, and always reads.
    pub(crate) fn take_at(&mut self, version: Option<i64>) -> Option<T> {
        let open = self.inner.upgrade()?;
        let mark = self.mark(version);
        if mark.is_some() && mark == self.seen {
            return None;
        }
        let mut inner = lock(&open);
        if mark.is_none() {
            read_answers_from_elsewhere(&mut inner);
        }
        let now = self.read_now(&inner);
        self.seen = mark;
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
        let Some(open) = self.inner.upgrade() else {
            return false;
        };
        let mut inner = lock(&open);
        read_answers_from_elsewhere(&mut inner);
        *slot_lock(&self.slot) = Some(waker.clone());
        !self.read_now(&inner).same(&self.last)
    }

    /// Forgets what the last read was marked with, so that the next look
    /// or take reads again: the events' look on the timer does it, so a
    /// change that no notify announced still comes within that look
    /// (NOC-1105).
    pub(crate) fn forget_mark(&mut self) {
        self.seen = None;
    }

    /// As [`Watch::changed`], with the data version `version` read for
    /// this look, as [`Watch::take_at`] takes it. A read that finds the
    /// same value marks it, so the next take reads nothing.
    pub(crate) fn changed_at(&mut self, waker: &Waker, version: Option<i64>) -> bool {
        let Some(open) = self.inner.upgrade() else {
            return false;
        };
        *slot_lock(&self.slot) = Some(waker.clone());
        let mark = self.mark(version);
        if mark.is_some() && mark == self.seen {
            return false;
        }
        let mut inner = lock(&open);
        if mark.is_none() {
            read_answers_from_elsewhere(&mut inner);
        }
        let changed = !self.read_now(&inner).same(&self.last);
        if !changed {
            self.seen = mark;
        }
        changed
    }

    /// What a read is marked with: the notify count and the data version
    /// given, or nothing without a version, so that the watch reads.
    fn mark(&self, version: Option<i64>) -> Option<(u64, i64)> {
        version.map(|version| (self.notified.load(Ordering::SeqCst), version))
    }

    /// The file's data version, after reading the relay's answers that
    /// another handle of the same file recorded: what [`Watch::take_at`]
    /// takes, read once for all the watches of one database. `None` when
    /// the database is gone or the read failed.
    pub(crate) fn data_version(&self) -> Option<i64> {
        let inner = self.inner.upgrade()?;
        let mut inner = lock(&inner);
        inner.view.read_answers_from_elsewhere().ok()?;
        inner.view.answers_seen_at()
    }

    fn read_now(&self, inner: &Inner) -> T {
        #[cfg(test)]
        WATCH_READS.with(|reads| reads.set(reads.get() + 1));
        (self.read)(inner)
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
    let notified = locked.status.notified.clone();
    let now = read(&locked);
    drop(locked);
    (
        now.clone(),
        Watch {
            inner: Arc::downgrade(inner),
            slot,
            last: now,
            read: Box::new(read),
            notified,
            seen: None,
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
