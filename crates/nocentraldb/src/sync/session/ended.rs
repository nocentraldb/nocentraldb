//! How a session ends without an error in the sync status: one line to
//! stderr names where and why (NOC-1060), since the status shows only an
//! error that stops syncing (RFC 0009, "Sync and status").

use std::sync::{Mutex, Weak};

use super::super::transport::Transport;
use super::{End, Session};
use crate::db::Inner;
#[cfg(test)]
use crate::db::lock;

/// The connection ended. An error code that stops syncing is reported by
/// [`Session::failed`]; whether the session made progress is filled in
/// when it ends.
pub(super) fn lost() -> End {
    End::Lost {
        progress: false,
        retry_after: None,
    }
}

/// The connection ended silently, at `at`, for `why`: the sync status
/// shows no error for it, so one line to stderr says where and why, with
/// codes, sizes, request ids and the local error's text, never a frame, a
/// key or content (NOC-1060). The test build keeps the line.
pub(super) fn ended(
    db: &Weak<Mutex<Inner>>,
    at: &str,
    why: impl std::fmt::Display,
) -> End {
    let line = format!("nocentraldb sync: session ended at {at}: {why}");
    eprintln!("{line}");
    #[cfg(test)]
    if let Some(inner) = db.upgrade()
        && let Some(sync) = lock(&inner).sync.as_mut()
    {
        sync.ends.push(line);
    }
    #[cfg(not(test))]
    let _ = db;
    lost()
}

impl<T: Transport> Session<'_, T> {
    /// The connection ended silently at `at`, for `why` ([`ended`]).
    pub(super) fn ended(&self, at: &str, why: impl std::fmt::Display) -> End {
        ended(self.db, at, why)
    }
}
