//! Whether the session may send: the app has not paused syncing since it
//! opened; and, in a test build, the largest messages sent and received.

use super::End;
use crate::db::Inner;

/// Whether the session may go on: the app has not paused syncing since
/// it opened.
pub(super) fn running(inner: &Inner) -> Result<(), End> {
    match inner.sync.as_ref().is_some_and(|sync| sync.halted) {
        true => Err(End::Paused),
        false => Ok(()),
    }
}

/// [`running`], before the session sends `message`; a test build also
/// keeps the size of the largest message sent (NOC-1025).
pub(super) fn sending(inner: &mut Inner, message: &[u8]) -> Result<(), End> {
    running(inner)?;
    #[cfg(test)]
    if let Some(sync) = inner.sync.as_mut() {
        sync.largest_sent = sync.largest_sent.max(message.len());
    }
    #[cfg(not(test))]
    let _ = message;
    Ok(())
}

/// In a test build, keeps the size of the largest message the relay sent
/// (NOC-1025).
pub(super) fn received(db: &std::sync::Weak<std::sync::Mutex<Inner>>, message: &[u8]) {
    #[cfg(test)]
    if let Some(inner) = db.upgrade()
        && let Some(sync) = crate::db::lock(&inner).sync.as_mut()
    {
        sync.largest_received = sync.largest_received.max(message.len());
    }
    #[cfg(not(test))]
    let _ = (db, message);
}
