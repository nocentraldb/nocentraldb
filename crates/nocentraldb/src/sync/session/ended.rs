//! How a session ends without an error in the sync status: the loop's
//! trace names where and why (NOC-1060), since the status shows only an
//! error that stops syncing (RFC 0009, "Sync and status").

use std::sync::{Mutex, Weak};

use super::super::transport::Transport;
use super::{End, Session};
use crate::db::Inner;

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
/// shows no error for it, so the loop's trace says where and why
/// (`trace`; NOC-1060).
pub(super) fn ended(db: &Weak<Mutex<Inner>>, at: &str, why: impl std::fmt::Display) -> End {
    super::super::trace::of(db, format_args!("session ended at {at}: {why}"));
    lost()
}

impl<T: Transport> Session<'_, T> {
    /// The connection ended silently at `at`, for `why` ([`ended`]).
    pub(super) fn ended(&self, at: &str, why: impl std::fmt::Display) -> End {
        ended(self.db, at, why)
    }
}
