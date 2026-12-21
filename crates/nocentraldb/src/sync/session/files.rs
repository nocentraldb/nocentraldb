//! Stored files on the way up (RFC 0022, "On a member", "Writing",
//! "Pushing when a file waits"; RFC 0007, "Stored files"; NOC-853): before
//! a space pushes, every stored file a write set in it and the relay has
//! not committed goes up, so a member that receives a change can load the
//! file it names at once.
//!
//! `file-upload` answers a URL for each part the relay does not hold yet,
//! as many as fit into one message; the session puts those parts, a few at
//! a time, and asks again, so a broken upload resumes from the parts still
//! missing. Then `file-commit` records the file, and the member's row
//! notes it as committed. A file the relay refuses, for the quota above
//! all, waits: the space pushes its changes anyway, its status says so,
//! and the next push tries the file again. A part whose URL refuses it
//! leaves the file waiting the same way.

use std::future::Future;
use std::pin::Pin;
use std::task::Poll;

use base64::Engine;
use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

use super::super::http;
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, with};

/// The relay's code for a file above the space's quota (RFC 0007, "The
/// errors").
const FILE_QUOTA: &str = "file_quota";

/// What became of one file's upload.
enum Went {
    /// The relay committed it.
    Committed,
    /// It waits for the next push: the relay refused it, for the quota
    /// when `quota`, or a part did not go up.
    Waits { quota: bool },
    /// The relay does not hold the space yet: the push of its genesis
    /// creates it.
    NoSpace,
}

/// The relay's code for a space it does not hold (RFC 0007, "The errors").
const UNKNOWN_SPACE: &str = "unknown_space";

/// How many parts of a file go up at once (RFC 0009, "Files": "a few
/// parts at a time"): at 8 MiB a part, 32 MiB in memory at most.
const AT_ONCE: usize = 4;

impl<T: Transport> Session<'_, T> {
    /// Uploads and commits every stored file of `space` that waits, before
    /// the space pushes. Whether the relay does not hold the space yet: a
    /// space created on this device uploads its files right after the push
    /// of its genesis then, before any change that adds another member
    /// goes up in a later push.
    pub(super) async fn upload_files(&mut self, space: SpaceId) -> Result<bool, End> {
        let files = with(self.db, |inner| crate::stored_file::waiting(inner, space))?;
        let mut quota = false;
        let mut committed = false;
        for id in files {
            match self.upload_file(space, id).await? {
                Went::Committed => committed = true,
                Went::Waits { quota: refused } => quota |= refused,
                Went::NoSpace => return Ok(true),
            }
        }
        with(self.db, |inner| {
            if quota {
                inner.file_quota.insert(space);
            } else if committed {
                inner.file_quota.remove(&space);
            }
        })?;
        Ok(false)
    }

    async fn upload_file(&mut self, space: SpaceId, id: FileId) -> Result<Went, End> {
        let read = with(self.db, |inner| {
            let store = inner.files.as_ref()?;
            let size = inner.view.stored_file(space, id).ok()??.sealed_size;
            Some((size, store.part_hashes(space, id).ok()?))
        })?;
        // A file the store no longer holds whole has nothing to upload.
        let Some((size, hashes)) = read else {
            return Ok(Went::Waits { quota: false });
        };
        loop {
            let req = self.req();
            self.send(wire::file_upload(req, space, id.0, size, &hashes))
                .await?;
            match self.ask(req).await? {
                Answer::FileUpload { stored: true, .. } => break,
                Answer::FileUpload { parts, .. } if parts.is_empty() => break,
                Answer::FileUpload { parts, .. } => {
                    for batch in parts.chunks(AT_ONCE) {
                        let mut puts = Vec::with_capacity(batch.len());
                        for (n, url) in batch {
                            let Some(hash) = usize::try_from(*n).ok().and_then(|n| hashes.get(n))
                            else {
                                return Ok(Went::Waits { quota: false });
                            };
                            let part = with(self.db, |inner| {
                                inner.files.as_ref()?.read_part(space, id, *n).ok()
                            })?;
                            let Some(part) = part else {
                                return Ok(Went::Waits { quota: false });
                            };
                            let checksum = base64::engine::general_purpose::STANDARD.encode(hash);
                            puts.push(async move {
                                http::put_part(url, &part, &checksum).await.is_ok()
                            });
                        }
                        if !all_went(puts).await {
                            return Ok(Went::Waits { quota: false });
                        }
                    }
                }
                Answer::Error { code, .. } if code == UNKNOWN_SPACE => return Ok(Went::NoSpace),
                Answer::Error { code, .. } => {
                    return Ok(Went::Waits {
                        quota: code == FILE_QUOTA,
                    });
                }
                answer => {
                    self.answer(space, answer)?;
                    return Ok(Went::Waits { quota: false });
                }
            }
        }
        let req = self.req();
        self.send(wire::file_commit(req, space, id.0)).await?;
        match self.ask(req).await? {
            Answer::FileCommitted { .. } => {
                with(self.db, |inner| {
                    let _ = inner.view.note_stored_file_committed(space, id);
                })?;
                Ok(Went::Committed)
            }
            Answer::Error { code, .. } => Ok(Went::Waits {
                quota: code == FILE_QUOTA,
            }),
            answer => {
                self.answer(space, answer)?;
                Ok(Went::Waits { quota: false })
            }
        }
    }
}

/// Whether every put of `puts`, run together, went up.
async fn all_went<F: Future<Output = bool>>(puts: Vec<F>) -> bool {
    let mut puts: Vec<Option<Pin<Box<F>>>> =
        puts.into_iter().map(|put| Some(Box::pin(put))).collect();
    let mut went = true;
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for slot in &mut puts {
            if let Some(put) = slot {
                match put.as_mut().poll(cx) {
                    Poll::Ready(ok) => {
                        went &= ok;
                        *slot = None;
                    }
                    Poll::Pending => pending = true,
                }
            }
        }
        match pending {
            true => Poll::Pending,
            false => Poll::Ready(()),
        }
    })
    .await;
    went
}
