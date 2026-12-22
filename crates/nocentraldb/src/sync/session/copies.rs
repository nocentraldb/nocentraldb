//! The copies of stored files a move waits for (RFC 0022, "Moving and
//! copying an object"; RFC 0007, "Stored files"; pm, 2026-12-22,
//! NOC-954): before a move is written, the relay copies each stored file
//! of its objects from the old space's store into the new space's, with
//! `file-copy`. A file whose upload is open waits until it is committed,
//! as the push uploads it. The copies go one after another, as every
//! request the session asks: each is one round trip, with no bytes.
//!
//! A refusal ends the move: `file_quota` as `fileQuota`, `not_member`,
//! `removed_member` and `not_allowed` as `notAllowed`. A failure on the
//! way is asked again a few times, after a growing wait, and then ends the
//! move as `unavailable`; so does a closed database.

use std::time::Duration;

use super::super::super::time;
use super::super::super::transport::Transport;
use super::super::super::wire::{self, Answer};
use super::super::{End, Session, with};
use crate::error::ErrorCode;
use crate::file_copies::CopyWanted;
use crate::file_loads::Failure;

/// How many times a copy that fails on the way is asked again.
const AGAIN: u32 = 3;

/// What the relay answered for one copy.
enum Copied {
    Done,
    Refused(Failure),
    Later(String),
}

impl<T: Transport> Session<'_, T> {
    /// Serves the copies a move waits for whose file the old space's store
    /// holds committed; the others wait for their upload.
    pub(super) async fn copy_files(&mut self) -> Result<(), End> {
        let copies = with(self.db, |inner| std::mem::take(&mut inner.loads.copies))?;
        let mut open = Vec::new();
        for wanted in copies {
            let uploading = with(self.db, |inner| {
                inner
                    .view
                    .stored_file(wanted.from, wanted.id)
                    .ok()
                    .flatten()
                    .is_some_and(|record| !record.committed)
            })?;
            if uploading {
                open.push(wanted);
                continue;
            }
            let answer = self.copy_again(&wanted).await?;
            let _ = wanted.reply.send(answer);
        }
        with(self.db, |inner| inner.loads.copies.extend(open))?;
        Ok(())
    }

    /// `file-copy` of `wanted`, asked again after a failure on the way.
    async fn copy_again(&mut self, wanted: &CopyWanted) -> Result<Result<(), Failure>, End> {
        let mut tries = 0;
        loop {
            match self.copy(wanted).await? {
                Copied::Done => return Ok(Ok(())),
                Copied::Refused(failure) => return Ok(Err(failure)),
                Copied::Later(code) if tries >= AGAIN => {
                    return Ok(Err((
                        ErrorCode::Unavailable,
                        crate::texts::error::stored_file_refused(code),
                    )));
                }
                Copied::Later(_) => {
                    tries += 1;
                    time::sleep(Duration::from_millis(100 << tries)).await;
                }
            }
        }
    }

    /// One `file-copy` of `wanted`.
    async fn copy(&mut self, wanted: &CopyWanted) -> Result<Copied, End> {
        let req = self.req();
        let request = wire::file_copy(req, wanted.from, wanted.to, wanted.id.0);
        self.send(request).await?;
        Ok(match self.ask(req).await? {
            Answer::FileCopied { .. } => Copied::Done,
            Answer::Error { code, .. } => {
                let text = crate::texts::error::stored_file_refused(&code);
                match code.as_str() {
                    "file_quota" => Copied::Refused((ErrorCode::FileQuota, text)),
                    "not_member" | "removed_member" | "not_allowed" => {
                        Copied::Refused((ErrorCode::NotAllowed, text))
                    }
                    _ => Copied::Later(code),
                }
            }
            _ => Copied::Later("unknown_error".to_owned()),
        })
    }
}
