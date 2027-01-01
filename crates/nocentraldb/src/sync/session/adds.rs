//! The asks of an `add` above a browser's cache limit (RFC 0022, "Large
//! files in a browser"; NOC-1084): the session asks the relay for each, on
//! its connection, one after another, and answers the add, which puts the
//! parts itself (`stored_file::large`).
//!
//! A refusal of the file, the space or the member ends the add: `file_quota`
//! as `fileQuota`, `file_too_large` as `fileTooLarge`, `not_member`,
//! `removed_member` and `not_allowed` as `notAllowed`, `file_mismatch` and
//! `unknown_request` as `unavailable`. Any other code, `unknown_space`
//! for a space whose genesis has not gone up yet included, is a failure on
//! the way, which the add asks again after a wait, as it does when the
//! connection ends (`file_adds::connection_ended`).

use super::super::super::transport::Transport;
use super::super::super::wire::{self, Answer};
use super::super::{End, Session, with};
use crate::error::ErrorCode;
use crate::file_adds::{AddAnswer, AddAsk, AddFailed, AddWanted, connection_ended};

/// The asks `add_files` holds out of the database while it asks. Dropped
/// with asks in it, because the session stopped while it asked, it ends
/// each as a lost connection.
struct Waiting(Vec<AddWanted>);

impl Drop for Waiting {
    fn drop(&mut self) {
        connection_ended(self.0.drain(..));
    }
}

impl<T: Transport> Session<'_, T> {
    /// Asks the relay for every ask an add waits on, in order. An ask of a
    /// space the relay did not admit on this connection ends its add at
    /// once with `Unavailable`, as a move's copy does.
    pub(super) async fn add_files(&mut self) -> Result<(), End> {
        let adds = with(self.db, |inner| std::mem::take(&mut inner.loads.adds))?;
        let mut queue = Waiting(adds);
        queue.0.reverse();
        while let Some(wanted) = queue.0.last() {
            // An add that was dropped, as its tab closed, waits for nothing.
            if wanted.reply.is_closed() {
                queue.0.pop();
                continue;
            }
            // A space the relay refused on this connection would hold the
            // add until its time without progress is over.
            let answer = match self.not_admitted.contains(&wanted.space) {
                true => Err(AddFailed::Refused((
                    ErrorCode::Unavailable,
                    crate::texts::error::STORED_FILE_NOT_ADMITTED.to_owned(),
                ))),
                false => self.ask_add(wanted.space, wanted.ask.clone()).await?,
            };
            if let Some(wanted) = queue.0.pop() {
                let _ = wanted.reply.send(answer);
            }
        }
        Ok(())
    }

    /// One ask of an add.
    async fn ask_add(
        &mut self,
        space: ncdb_core::ids::SpaceId,
        ask: AddAsk,
    ) -> Result<Result<AddAnswer, AddFailed>, End> {
        let req = self.req();
        let message = match &ask {
            AddAsk::Upload { id, size, hashes } => {
                wire::file_upload(req, space, id.0, *size, hashes)
            }
            AddAsk::Commit { id } => wire::file_commit(req, space, id.0),
        };
        self.send(message).await?;
        Ok(match (self.ask(req).await?, ask) {
            (Answer::FileUpload { stored: true, .. }, AddAsk::Upload { .. }) => {
                Ok(AddAnswer::Stored)
            }
            (Answer::FileUpload { parts, .. }, AddAsk::Upload { .. }) => {
                Ok(AddAnswer::Parts(parts))
            }
            (Answer::FileCommitted { .. }, AddAsk::Commit { .. }) => Ok(AddAnswer::Committed),
            (
                Answer::Error {
                    code, retry_after, ..
                },
                _,
            ) => Err(meaning(&code, retry_after)),
            _ => Err(AddFailed::Later(None)),
        })
    }
}

/// What the relay's `code` for an ask of an add means.
fn meaning(code: &str, retry_after: Option<u64>) -> AddFailed {
    let refused =
        |as_code| AddFailed::Refused((as_code, crate::texts::error::stored_file_refused(code)));
    match code {
        "file_quota" => refused(ErrorCode::FileQuota),
        "file_too_large" => refused(ErrorCode::FileTooLarge),
        "not_member" | "removed_member" | "not_allowed" => refused(ErrorCode::NotAllowed),
        // Asked again, the add would meet the same code.
        "file_mismatch" | "unknown_request" => refused(ErrorCode::Unavailable),
        _ => AddFailed::Later(retry_after),
    }
}

#[cfg(test)]
mod tests {
    use super::meaning;
    use crate::error::ErrorCode;
    use crate::file_adds::AddFailed;

    fn code(answer: AddFailed) -> Option<ErrorCode> {
        match answer {
            AddFailed::Refused((code, _)) => Some(code),
            AddFailed::Later(_) => None,
        }
    }

    #[test]
    fn a_refusal_of_the_file_the_space_or_the_member_ends_the_add_and_anything_else_waits() {
        assert_eq!(
            code(meaning("file_quota", None)),
            Some(ErrorCode::FileQuota)
        );
        assert_eq!(
            code(meaning("file_too_large", None)),
            Some(ErrorCode::FileTooLarge)
        );
        for refusal in ["not_member", "removed_member", "not_allowed"] {
            assert_eq!(code(meaning(refusal, None)), Some(ErrorCode::NotAllowed));
        }
        assert_eq!(
            code(meaning("file_mismatch", None)),
            Some(ErrorCode::Unavailable)
        );
        for later in [
            "unknown_space",
            "rate_limited",
            "unavailable",
            "internal_error",
        ] {
            assert_eq!(code(meaning(later, None)), None, "{later}");
        }
        assert!(matches!(
            meaning("rate_limited", Some(7)),
            AddFailed::Later(Some(7))
        ));
    }
}
