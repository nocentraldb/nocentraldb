//! The copies of stored files a move waits for (RFC 0022, "Moving and
//! copying an object"; NOC-954): what `space.move_objects` hands the
//! session, which asks the relay for each (`sync::session::copies`).

use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::sealed_file::FileId;
use tokio::sync::oneshot;

use crate::db::Inner;
use crate::error::ErrorCode;
use crate::file_loads::Failure;

/// A copy of the committed file `id` from the store of `from` into that of
/// `to`, which a move waits for (NOC-954).
pub(crate) struct CopyWanted {
    pub(crate) from: CoreSpaceId,
    pub(crate) to: CoreSpaceId,
    pub(crate) id: FileId,
    pub(crate) reply: oneshot::Sender<Result<(), Failure>>,
    /// How many times the copy failed on the way.
    pub(crate) tries: u32,
}

impl CopyWanted {
    /// The copy of `id` from `from` into `to`, and what its move waits on.
    pub(crate) fn new(
        from: CoreSpaceId,
        to: CoreSpaceId,
        id: FileId,
    ) -> (CopyWanted, oneshot::Receiver<Result<(), Failure>>) {
        let (reply, wait) = oneshot::channel();
        let wanted = CopyWanted {
            from,
            to,
            id,
            reply,
            tries: 0,
        };
        (wanted, wait)
    }
}

/// Ends each of `copies` as `unavailable`: the connection to the relay
/// ended, or syncing paused, while their moves waited (pm, 2026-12-22,
/// NOC-954).
pub(crate) fn connection_ended(copies: impl IntoIterator<Item = CopyWanted>) {
    for wanted in copies {
        let _ = wanted.reply.send(Err((
            ErrorCode::Unavailable,
            crate::texts::error::MOVE_FILES_CONNECTION_ENDED.to_owned(),
        )));
    }
}

/// Ends every copy a move waits for, as the connection ended.
pub(crate) fn end_all(inner: &mut Inner) {
    connection_ended(std::mem::take(&mut inner.loads.copies));
}

/// What a test sets for the copies a move waits for.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct CopyTest {
    pub(crate) hold: bool,
    pub(crate) answer: Option<&'static str>,
    pub(crate) asked: u32,
}
