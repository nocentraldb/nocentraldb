//! The view's own report (RFC 0009, "Sync and status": `db.view`; RFC
//! 0006, "What a rebuild costs"), with the Rust names the owner decided on
//! NOC-227: `db.view()` gives a [`ViewReport`], whose `current()` gives a
//! [`ViewStatus`] and whose `subscribe()` follows it. It says whether a
//! rebuild of the view runs, and how far it is, in frames of the log.
//!
//! `Db::open` resolves before a rebuild ends (RFC 0009, "What `nc.open`
//! does", step 4). The app reads the old view meanwhile, and the SDK runs
//! the rebuild a page at a time, in the background. It holds the database's lock
//! for one page only, so reads and writes go on between pages. Once the
//! core swaps the new view in, the SDK reads and writes by the new model,
//! and every subscription is told its data may have changed.

use futures_core::Stream;

use crate::db::{Db, Inner};

pub(crate) use rebuild::start;

/// The report of the view, from [`Db::view`].
#[derive(Debug)]
pub struct ViewReport<'a> {
    db: &'a Db,
}

/// What [`ViewReport::current`] gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ViewStatus {
    /// How far a rebuild of the view is, or `None` when none runs.
    pub rebuild: Option<RebuildProgress>,
}

/// The view's status holds no reading of the clock.
impl crate::sync::Same for ViewStatus {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

/// How far a rebuild of the view is, in frames of the log: `folded` of
/// `total`. The total grows while changes arrive during the rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RebuildProgress {
    /// The frames the rebuild has folded.
    pub folded: u64,
    /// The frames of the log.
    pub total: u64,
}

impl Db {
    /// The report of the view: whether a rebuild runs, and how far it is.
    pub fn view(&self) -> ViewReport<'_> {
        ViewReport { db: self }
    }
}

impl ViewReport<'_> {
    /// The status as it is now.
    pub fn current(&self) -> ViewStatus {
        status(&self.db.lock())
    }

    /// Follows the status: the stream yields it at once, and again
    /// whenever it changes. Dropping the stream stops it.
    pub fn subscribe(&self) -> impl Stream<Item = ViewStatus> + Unpin + use<> {
        crate::sync::follow(&self.db.inner, status)
    }
}

#[cfg(any(test, feature = "bridge"))]
impl ViewReport<'_> {
    /// The status now, and a [`Watch`](crate::sync::Watch) of it from now
    /// on, for the bridge's events (NOC-315).
    pub(crate) fn watch(&self) -> (ViewStatus, crate::sync::Watch<ViewStatus>) {
        crate::sync::watch(&self.db.inner, status)
    }
}

/// The view's status in the database `inner`.
fn status(inner: &Inner) -> ViewStatus {
    ViewStatus {
        rebuild: inner
            .view
            .rebuild_progress()
            .map(|progress| RebuildProgress {
                folded: progress.folded,
                total: progress.total,
            }),
    }
}

/// The rebuild of the view, a page at a time: natively in a thread of its
/// own; in the browser, where wasm32 starts no thread, as a task on the
/// event loop of the worker that opened the database, which gives the
/// worker's messages a turn between pages (NOC-778).
mod rebuild {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex, Weak};

    use crate::db::{Inner, lock};
    use crate::handle::Shared;
    use crate::subscribe::{Folded, Origin, touched};

    /// How many frames of the log the rebuild folds while it holds the lock.
    const PAGE: usize = 128;

    /// How long the rebuild thread rests between two pages at most, while
    /// a thread waits for a database's lock (`crate::lock`, NOC-895). It
    /// rests only while one waits, so a rebuild nobody waits for costs
    /// nothing more. A waiting thread wakes and takes the lock well within
    /// the bound; the bound keeps a rebuild going while threads wait for
    /// other databases' locks. At worst, when a thread waits at every page,
    /// it adds 1 ms per page of 128 frames: about 8 s for a log of
    /// 1,000,000 frames.
    #[cfg(not(target_arch = "wasm32"))]
    const PAUSE: std::time::Duration = std::time::Duration::from_millis(1);

    /// Rests between two pages while a thread waits for a database's
    /// lock, up to [`PAUSE`].
    #[cfg(not(target_arch = "wasm32"))]
    fn rest() {
        let until = std::time::Instant::now() + PAUSE;
        while crate::lock::waiting() && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
    }

    /// Runs the rebuild of the database `inner`'s view, when one runs. It
    /// stops once the rebuild ends, fails or the database is dropped. A
    /// rebuild that fails stays reported and starts again at the next open.
    /// Natively, the app's last handle stops the thread between two pages
    /// and waits for it to end (`crate::handle`, NOC-893).
    pub(crate) fn start(inner: &Shared) {
        if lock(inner).view.rebuild_progress().is_none() {
            return;
        }
        let db = Arc::downgrade(&**inner);
        #[cfg(not(target_arch = "wasm32"))]
        {
            use tokio::sync::oneshot::error::TryRecvError;

            let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
            let started = std::thread::Builder::new()
                .name("nocentraldb-rebuild".into())
                .spawn(move || {
                    while matches!(stopped.try_recv(), Err(TryRecvError::Empty)) && page(&db) {
                        rest();
                    }
                });
            if let Ok(thread) = started {
                inner.stops_with(crate::handle::Stop { stop, thread });
            }
        }
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            while page(&db) {
                crate::sync::time::yield_now().await;
            }
        });
    }

    /// Folds the next page under the database's lock, and answers whether
    /// another page follows.
    fn page(db: &Weak<Mutex<Inner>>) -> bool {
        let Some(inner) = db.upgrade() else {
            return false;
        };
        let mut inner = lock(&inner);
        let step = inner.view.rebuild_step(PAGE);
        if matches!(step, Ok(None)) {
            swapped(&mut inner);
        }
        inner.status.notify();
        matches!(step, Ok(Some(_)))
    }
    /// After the swap: the SDK reads and writes by the view's new model, and
    /// every subscription reads its data again.
    fn swapped(inner: &mut Inner) {
        inner.model = Arc::new(crate::account::app_model(&inner.view.read_model()));
        let collections: BTreeSet<String> = inner.model.collections.keys().cloned().collect();
        let spaces: Vec<_> = inner.spaces.keys().copied().collect();
        // A swap folds no change: subscriptions read again, and no object
        // is named as touched.
        for space in spaces {
            touched(
                &mut inner.watchers,
                &Folded {
                    space,
                    collections: &collections,
                    touched: &[],
                    origin: Origin::Remote,
                },
            );
        }
    }
}
