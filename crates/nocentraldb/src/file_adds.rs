//! What an `add` above a browser's cache limit asks the relay for (RFC
//! 0022, "Large files in a browser"; NOC-1084): the URLs of the parts the
//! relay lacks, with `file-upload`, and the commit, with `file-commit`.
//! The call hands each ask to the session, which asks the relay on its
//! connection (`sync::session::adds`), and puts the parts itself.

use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::sealed_file::FileId;
use tokio::sync::oneshot;

use crate::db::Inner;
use crate::file_loads::Failure;

/// What an add asks the relay for. Only the bridge makes such an add.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, feature = "bridge")), allow(dead_code))]
pub(crate) enum AddAsk {
    /// The URLs of the parts of the file the relay lacks.
    Upload {
        id: FileId,
        size: u64,
        hashes: Vec<[u8; 32]>,
    },
    /// The commit of the file, whose parts are all up.
    Commit { id: FileId },
}

/// What the relay answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AddAnswer {
    /// The URL of each part the relay lacks, by its index; none when it
    /// holds them all.
    Parts(Vec<(u64, String)>),
    /// The relay holds the file committed already.
    Stored,
    /// The relay committed the file.
    Committed,
}

/// Why an ask of an add got no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AddFailed {
    /// The relay refused the file, the space or the member: the add ends.
    Refused(Failure),
    /// A failure on the way, or a connection that ended: the add asks
    /// again after a wait, at least the `retry_after` seconds the relay
    /// asked for.
    Later(Option<u64>),
}

/// One ask of an add, and where its answer goes.
pub(crate) struct AddWanted {
    pub(crate) space: CoreSpaceId,
    pub(crate) ask: AddAsk,
    pub(crate) reply: oneshot::Sender<Result<AddAnswer, AddFailed>>,
}

impl AddWanted {
    /// The ask `ask` for `space`, and what its add waits on.
    #[cfg_attr(not(any(test, feature = "bridge")), allow(dead_code))]
    pub(crate) fn new(
        space: CoreSpaceId,
        ask: AddAsk,
    ) -> (AddWanted, oneshot::Receiver<Result<AddAnswer, AddFailed>>) {
        let (reply, wait) = oneshot::channel();
        (AddWanted { space, ask, reply }, wait)
    }
}

/// Answers each of `adds` as a failure on the way: the connection to the
/// relay ended, or syncing paused, while their adds waited. The add asks
/// again, a few times, before it gives up (`stored_file::large`).
pub(crate) fn connection_ended(adds: impl IntoIterator<Item = AddWanted>) {
    for wanted in adds {
        let _ = wanted.reply.send(Err(AddFailed::Later(None)));
    }
}

/// Ends every ask an add waits on, as the connection ended.
pub(crate) fn end_all(inner: &mut Inner) {
    connection_ended(std::mem::take(&mut inner.loads.adds));
}
