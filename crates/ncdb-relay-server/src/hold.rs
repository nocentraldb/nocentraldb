//! A test's hold on `welcome` (NOC-1022): it pauses the opening of a
//! connection of one member right after the relay read the member's
//! spaces, until the test releases it. A test then adds the member to a
//! space in that gap. Built only for the crate's tests.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use ncdb_core::ids::MemberId;
use tokio::sync::oneshot;

/// What an opening that reaches the gap takes: whom to tell, and what to
/// wait for.
struct Armed {
    reached: oneshot::Sender<()>,
    released: oneshot::Receiver<()>,
}

/// The holds armed, by member id.
static ARMED: Mutex<BTreeMap<[u8; 32], Armed>> = Mutex::new(BTreeMap::new());

fn armed() -> MutexGuard<'static, BTreeMap<[u8; 32], Armed>> {
    ARMED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A test's hold on the next opening of a connection of one member.
pub(crate) struct Hold {
    reached: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

/// Holds the next connection of `member` right after `welcome` read its
/// spaces.
pub(crate) fn after_read(member: MemberId) -> Hold {
    let (reached, reached_rx) = oneshot::channel();
    let (release, released) = oneshot::channel();
    armed().insert(member.0, Armed { reached, released });
    Hold {
        reached: reached_rx,
        release,
    }
}

impl Hold {
    /// Waits until the opening reached the gap, at most 10 s.
    pub(crate) async fn reached(&mut self) {
        let reached = tokio::time::timeout(Duration::from_secs(10), &mut self.reached);
        assert!(
            matches!(reached.await, Ok(Ok(()))),
            "the opening did not reach the hold"
        );
    }

    /// Lets the opening go on.
    pub(crate) fn release(self) {
        let _ = self.release.send(());
    }
}

/// Waits at the gap when a test holds the opening of `member`'s
/// connection.
pub(crate) async fn at_read(member: MemberId) {
    let Some(armed) = armed().remove(&member.0) else {
        return;
    };
    let _ = armed.reached.send(());
    let _ = armed.released.await;
}
