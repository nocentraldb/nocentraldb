//! A test's hold on `Db::open` (NOC-950): it pauses the open of the
//! database in one directory after its view read the log and before its
//! sync loads the cursors, until the test releases it. A test then lands
//! another handle's confirmation in that gap, as NOC-913's race needs,
//! without running many rounds. Built only for the crate's tests.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use tokio::sync::oneshot;

/// What an open that reaches the gap takes: whom to tell, and what to wait
/// for.
struct Armed {
    reached: oneshot::Sender<()>,
    released: oneshot::Receiver<()>,
}

/// The holds armed, by canonical directory of the database.
static ARMED: Mutex<BTreeMap<PathBuf, Armed>> = Mutex::new(BTreeMap::new());

fn armed() -> MutexGuard<'static, BTreeMap<PathBuf, Armed>> {
    ARMED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A test's hold on the next open of one database with a relay. Dropping
/// it releases the open.
pub(crate) struct Hold {
    reached: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

/// Holds the next open of the database in the existing directory `dir`
/// before its sync loads the cursors.
pub(crate) fn before_cursors(dir: &Path) -> Hold {
    let dir = std::fs::canonicalize(dir).expect("the database's directory exists");
    let (reached, reached_rx) = oneshot::channel();
    let (release, released) = oneshot::channel();
    armed().insert(dir, Armed { reached, released });
    Hold {
        reached: reached_rx,
        release,
    }
}

impl Hold {
    /// Waits until the open reached the gap, at most 10 s.
    pub(crate) async fn reached(&mut self) {
        let reached = super::time::timeout(std::time::Duration::from_secs(10), &mut self.reached);
        assert!(
            matches!(reached.await, Ok(Ok(()))),
            "the open did not reach the hold"
        );
    }

    /// Lets the open go on.
    pub(crate) fn release(self) {
        let _ = self.release.send(());
    }
}

/// Waits at the gap when a test holds the open of `db`'s directory.
pub(crate) async fn at_cursors(db: &crate::Db) {
    let dir = db.lock().held.as_ref().map(|held| held.path().to_owned());
    let Some(armed) = dir.and_then(|dir| armed().remove(&dir)) else {
        return;
    };
    let _ = armed.reached.send(());
    let _ = armed.released.await;
}
