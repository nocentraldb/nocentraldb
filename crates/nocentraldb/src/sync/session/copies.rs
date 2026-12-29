//! The copies of stored files a move waits for (RFC 0022, "Moving and
//! copying an object"; RFC 0007, "Stored files"; pm, 2026-12-22,
//! NOC-954): before a move is written, the relay copies each stored file
//! of its objects from the old space's store into the new space's, with
//! `file-copy`. A file whose upload is open waits until it is committed,
//! as the push uploads it; one whose upload the relay refused, or that
//! the upload gave up on, ends the move at once, with the upload's code.
//! The copies go one after another, as every request the session asks:
//! each is one round trip, with no bytes. A copy whose move was dropped
//! is not asked.
//!
//! A refusal ends the move: `file_quota` as `fileQuota`, `not_member`,
//! `removed_member` and `not_allowed` as `notAllowed`. A code that a copy
//! asked again would meet again ends it as `unavailable`; so does
//! `unknown_space`, unless the new space's genesis has not gone up yet,
//! which the copy waits for, as a push does. A failure on the way waits as
//! an upload does, at least the `retry_after` the relay asked for, and is
//! asked again a few times, then ends the move as `unavailable`. A
//! connection that ends ends every move that waits (`file_copies`).

use std::collections::VecDeque;

use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

use super::super::super::run::FIRST;
use super::super::super::time::Instant;
use super::super::super::transport::Transport;
use super::super::super::wire::{self, Answer};
use super::super::files::FileUploads;
use super::super::{End, Session, with};
use crate::db::Inner;
use crate::error::ErrorCode;
use crate::file_copies::{CopyWanted, connection_ended};
use crate::file_loads::Failure;

/// How many times a copy that fails on the way is asked again.
const AGAIN: u32 = 3;

/// What the relay answered for one copy.
enum Copied {
    Done,
    Refused(Failure),
    /// The relay does not hold a space of the copy.
    NoSpace(String),
    Later(String, Option<u64>),
}

/// Where the upload of the file a copy waits for stands.
enum Upload {
    /// The relay holds the file, or the old space's store holds no record
    /// of it, which the relay's answer then says.
    Committed,
    Open,
    Failed(Failure),
}

/// The copies `copy_files` holds out of the database while it asks, in
/// order. Dropped with copies in it, because the session stopped while it
/// asked, as when syncing pauses or the connection ends, it ends each as
/// a lost connection.
struct Waiting(VecDeque<CopyWanted>);

impl Waiting {
    /// Answers the first copy.
    fn answer(&mut self, answer: Result<(), Failure>) {
        if let Some(wanted) = self.0.pop_front() {
            let _ = wanted.reply.send(answer);
        }
    }

    /// Moves the first copy to `kept`, to wait.
    fn keep(&mut self, kept: &mut Waiting) {
        kept.0.extend(self.0.pop_front());
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        connection_ended(self.0.drain(..));
    }
}

impl<T: Transport> Session<'_, T> {
    /// Serves the copies a move waits for whose file the old space's store
    /// holds committed; the others wait for their upload, or end with it.
    /// A copy of a space the relay did not admit ends at once. The copies
    /// it holds while it asks end as a lost connection if the session
    /// stops meanwhile, as when syncing pauses (`Waiting`).
    pub(super) async fn copy_files(&mut self) -> Result<(), End> {
        let copies = with(self.db, |inner| std::mem::take(&mut inner.loads.copies))?;
        #[cfg(test)]
        let hold = with(self.db, |inner| inner.loads.copy_test.hold)?;
        #[cfg(not(test))]
        let hold = false;
        let mut queue = Waiting(copies.into());
        let mut kept = Waiting(VecDeque::new());
        while let Some(wanted) = queue.0.front() {
            let key = (wanted.from, wanted.to, wanted.id);
            let (id, to, tries) = (wanted.id, wanted.to, wanted.tries);
            // A move that was dropped waits for nothing.
            if wanted.reply.is_closed() {
                self.files.copies.cleared(key);
                queue.0.pop_front();
                continue;
            }
            if hold || self.files.copies.waiting(key, Instant::now()) {
                queue.keep(&mut kept);
                continue;
            }
            // Its copy or upload would wait for the whole connection.
            if self.not_admitted.contains(&wanted.from) || self.not_admitted.contains(&to) {
                let text = crate::texts::error::MOVE_FILES_NOT_ADMITTED.to_owned();
                queue.answer(Err((ErrorCode::Unavailable, text)));
                continue;
            }
            match with(self.db, |inner| upload(inner, &self.files, wanted))? {
                Upload::Committed => {}
                Upload::Open => {
                    queue.keep(&mut kept);
                    continue;
                }
                Upload::Failed(failure) => {
                    queue.answer(Err(failure));
                    continue;
                }
            }
            let answer = match self.copy(wanted).await? {
                Copied::Done => Ok(()),
                Copied::Refused(failure) => Err(failure),
                Copied::NoSpace(_) if with(self.db, |inner| no_genesis(inner, to))? => {
                    self.files.copies.refused(key);
                    queue.keep(&mut kept);
                    continue;
                }
                Copied::NoSpace(code) => Err((
                    ErrorCode::Unavailable,
                    crate::texts::error::move_file_not_copied(id, code),
                )),
                Copied::Later(code, _) if tries >= AGAIN => Err((
                    ErrorCode::Unavailable,
                    crate::texts::error::move_file_not_copied(id, code),
                )),
                Copied::Later(_, retry_after) => {
                    self.files.copies.refused(key);
                    if let Some(secs) = retry_after {
                        let wait = std::time::Duration::from_secs(secs);
                        self.files.copies.at_least(key, wait);
                    }
                    if let Some(wanted) = queue.0.front_mut() {
                        wanted.tries += 1;
                    }
                    queue.keep(&mut kept);
                    continue;
                }
            };
            self.files.copies.cleared(key);
            queue.answer(answer);
        }
        with(self.db, |inner| inner.loads.copies.extend(kept.0.drain(..)))?;
        Ok(())
    }

    /// One `file-copy` of `wanted`.
    async fn copy(&mut self, wanted: &CopyWanted) -> Result<Copied, End> {
        #[cfg(test)]
        {
            let answer = with(self.db, |inner| {
                inner.loads.copy_test.asked += 1;
                inner.loads.copy_test.answer
            })?;
            if let Some(code) = answer {
                return Ok(copied(wanted.id, code.to_owned(), None));
            }
        }
        let req = self.req();
        let request = wire::file_copy(req, wanted.from, wanted.to, wanted.id.0);
        self.send(request).await?;
        Ok(match self.ask(req).await? {
            Answer::FileCopied { .. } => Copied::Done,
            Answer::Error {
                code, retry_after, ..
            } => copied(wanted.id, code, retry_after),
            _ => Copied::Later("unknown_error".to_owned(), None),
        })
    }
}

/// What the relay's `code` for the copy of `id` means (pm, 2026-12-22,
/// NOC-954).
fn copied(id: FileId, code: String, retry_after: Option<u64>) -> Copied {
    let refused = |as_code| {
        Copied::Refused((
            as_code,
            crate::texts::error::move_file_not_copied(id, &code),
        ))
    };
    match code.as_str() {
        "file_quota" => refused(ErrorCode::FileQuota),
        "not_member" | "removed_member" | "not_allowed" => refused(ErrorCode::NotAllowed),
        // Asked again, the copy would meet the same code.
        "file_missing" | "unknown_request" | "file_deleted" => refused(ErrorCode::Unavailable),
        "unknown_space" => Copied::NoSpace(code),
        _ => Copied::Later(code, retry_after),
    }
}

/// Where the upload of the file `wanted` copies stands: a refusal of the
/// last upload of its space, the space's quota, and a file the upload gave
/// up on end the copy (pm, 2026-12-22, NOC-954).
fn upload(inner: &Inner, files: &FileUploads, wanted: &CopyWanted) -> Upload {
    let (space, id) = (wanted.from, wanted.id);
    let open = inner
        .view
        .stored_file(space, id)
        .ok()
        .flatten()
        .is_some_and(|record| !record.committed);
    if !open {
        return Upload::Committed;
    }
    if files.given_up.contains(&(space, id)) {
        return Upload::Failed((
            ErrorCode::Unavailable,
            crate::texts::error::move_file_lost(id),
        ));
    }
    let code = match files.refused.get(&(space, id)) {
        Some(code) => code.as_str(),
        None if inner.loads.quota.contains(&space) => "file_quota",
        // Failed on the way as many times in a row as a copy may, with
        // nothing going up: it ends as a copy that keeps failing does.
        None if files
            .retries
            .wait(space)
            .is_some_and(|wait| wait >= FIRST * 2u32.pow(AGAIN)) =>
        {
            let text = crate::texts::error::move_file_upload_stuck(id);
            return Upload::Failed((ErrorCode::Unavailable, text));
        }
        None => return Upload::Open,
    };
    let as_code = match code {
        "file_quota" => ErrorCode::FileQuota,
        "file_too_large" => ErrorCode::FileTooLarge,
        "not_allowed" | "not_member" | "removed_member" => ErrorCode::NotAllowed,
        _ => ErrorCode::Unavailable,
    };
    Upload::Failed((as_code, crate::texts::error::move_file_not_copied(id, code)))
}

/// Whether the relay has not confirmed the genesis of `space` yet, which a
/// push sends first.
fn no_genesis(inner: &Inner, space: SpaceId) -> bool {
    let genesis = inner
        .spaces
        .get(&space)
        .and_then(|state| state.checks.resolved().genesis());
    let Some(genesis) = genesis else { return false };
    inner
        .view
        .unconfirmed(space)
        .is_ok_and(|changes| changes.iter().any(|change| change.id() == genesis))
}

#[cfg(test)]
mod tests {
    use super::{Copied, copied};
    use crate::error::ErrorCode;
    use ncdb_core::sealed_file::FileId;

    fn as_code(code: &str) -> Option<ErrorCode> {
        match copied(FileId([7; 32]), code.to_owned(), None) {
            Copied::Refused((code, _)) => Some(code),
            _ => None,
        }
    }

    #[test]
    fn each_code_of_the_relay_ends_a_copy_or_asks_it_again() {
        assert_eq!(as_code("file_quota"), Some(ErrorCode::FileQuota));
        for member in ["not_member", "removed_member", "not_allowed"] {
            assert_eq!(as_code(member), Some(ErrorCode::NotAllowed), "{member}");
        }
        for last in ["file_missing", "unknown_request", "file_deleted"] {
            assert_eq!(as_code(last), Some(ErrorCode::Unavailable), "{last}");
        }
        let space = copied(FileId([7; 32]), "unknown_space".into(), None);
        assert!(matches!(space, Copied::NoSpace(_)));
        let limited = copied(FileId([7; 32]), "rate_limited".into(), Some(3));
        assert!(matches!(limited, Copied::Later(_, Some(3))));
        let away = copied(FileId([7; 32]), "unavailable".into(), None);
        assert!(matches!(away, Copied::Later(_, None)));
    }
}
