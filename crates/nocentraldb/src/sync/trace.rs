//! What a sync loop writes to stderr when the app's process runs with
//! `NCDB_SYNC_TRACE=1` (NOC-1060): each loop has a number of its own in
//! the process, and says when it starts, connects, is connected, pauses
//! and stops, and where and why a session ended that the sync status
//! shows no error for. Two loops on one database show as two numbers.
//! A line holds the step, the relay's codes, close codes, request ids,
//! sizes and the local error's text, never a frame, a key, an id of a
//! space or a person, or other content. The test build keeps every line
//! of a loop in its sync state, whatever the variable says.

use std::fmt::Display;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, Weak};

/// Every line the loops of the test process wrote, or would have written,
/// also once their database is gone, as `stopped` is.
#[cfg(test)]
static WRITTEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The lines the loops of the test process wrote so far.
#[cfg(test)]
pub(crate) fn written() -> Vec<String> {
    WRITTEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

use crate::db::{Inner, lock};

/// The loops started in this process so far.
static LOOPS: AtomicU64 = AtomicU64::new(0);

/// The number of a new loop: 1, 2, ... in the process.
pub(super) fn next_loop() -> u64 {
    LOOPS.fetch_add(1, Ordering::Relaxed) + 1
}

/// Whether the process runs with `NCDB_SYNC_TRACE=1`, read once.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("NCDB_SYNC_TRACE").as_deref() == Ok("1"))
}

/// Writes `line`, which names its loop, to stderr when tracing is on.
pub(super) fn write(line: &str) {
    #[cfg(test)]
    WRITTEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(line.to_owned());
    if on() {
        eprintln!("nocentraldb sync: {line}");
    }
}

/// Writes what the loop of the database `inner`, which the caller holds,
/// did.
pub(super) fn held(inner: &mut Inner, what: impl Display) {
    let Some(sync) = inner.sync.as_mut() else {
        return;
    };
    let line = format!("loop {} {what}", sync.loop_id);
    write(&line);
    #[cfg(test)]
    sync.trace.push(line);
}

/// Writes what the loop of the database `db` did, unless it is gone.
pub(super) fn of(db: &Weak<Mutex<Inner>>, what: impl Display) {
    if let Some(inner) = db.upgrade() {
        held(&mut lock(&inner), what);
    }
}

/// What kind of member the database authenticates as, for the
/// `connected` line: never its id.
pub(super) fn member_kind(inner: &Inner) -> &'static str {
    use crate::keys::Account;
    use ncdb_core::membership::MemberKind;
    match (&inner.account, inner.kind) {
        (Account::None, _) => "a device waiting to be paired",
        (_, MemberKind::Device) => "a device",
        (_, MemberKind::Agent) => "an agent",
        (_, MemberKind::SubAgent) => "a sub-agent",
    }
}
