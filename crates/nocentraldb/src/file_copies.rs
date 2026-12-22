//! The copies of stored files a move waits for (RFC 0022, "Moving and
//! copying an object"; NOC-954): what `space.move_objects` hands the
//! session, which asks the relay for each (`sync::session::copies`).

use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::sealed_file::FileId;
use tokio::sync::oneshot;

use crate::file_loads::Failure;

/// A copy of the committed file `id` from the store of `from` into that of
/// `to`, which a move waits for (NOC-954).
pub(crate) struct CopyWanted {
    pub(crate) from: CoreSpaceId,
    pub(crate) to: CoreSpaceId,
    pub(crate) id: FileId,
    pub(crate) reply: oneshot::Sender<Result<(), Failure>>,
}

/// What a test sets for the copies a move waits for.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct CopyTest {
    pub(crate) hold: bool,
    pub(crate) answer: Option<&'static str>,
    pub(crate) asked: u32,
}
