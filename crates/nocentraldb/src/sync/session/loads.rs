//! Stored files on the way down (RFC 0022, "Loading on demand"; RFC 0007,
//! "Stored files"; NOC-853): the session serves the loads `keep` and
//! `save` wait for (`crate::file_loads`). For `save` it asks `file-fetch`
//! for a URL and hands it over; for `keep` it downloads the sealed bytes
//! into the store, from the first chunk of a `.part` that did not verify
//! on, so a broken download resumes. A file the relay does not hold reads
//! `waiting` until the space's next changes arrive; one whose bytes do not
//! open reads `damaged`. A download that breaks off ends the connection,
//! and the next one resumes it.

use ncdb_core::file_store::StoreError;
use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, lost, with};
use crate::error::ErrorCode;
use crate::file_loads::Failure;
use crate::stored_file::{File, FileState};

/// The relay's code for a file its store does not hold (RFC 0007, "The
/// errors").
const FILE_MISSING: &str = "file_missing";
/// The relay's code for parts that do not match the file.
const FILE_MISMATCH: &str = "file_mismatch";

/// What `file-fetch` gave.
enum Fetched {
    Url(String, u64),
    Missing,
    Mismatch,
    Refused(Failure),
}

fn damaged(message: String) -> Failure {
    (ErrorCode::FileDamaged, message)
}

impl<T: Transport> Session<'_, T> {
    /// Serves every load that waits.
    pub(super) async fn load_files(&mut self) -> Result<(), End> {
        let urls = with(self.db, |inner| std::mem::take(&mut inner.loads.urls))?;
        for wanted in urls {
            let answer = match self.fetch(wanted.space, wanted.id).await? {
                Fetched::Url(url, size) => Ok((url, size)),
                Fetched::Missing | Fetched::Refused(_) => Err((
                    ErrorCode::Unavailable,
                    crate::texts::error::stored_file_refused(FILE_MISSING),
                )),
                Fetched::Mismatch => Err(damaged(FILE_MISMATCH.to_owned())),
            };
            let _ = wanted.reply.send(answer);
        }
        let wanted: Vec<(SpaceId, File)> = with(self.db, |inner| {
            let loads = &inner.loads;
            loads
                .wanted
                .iter()
                .filter(|(key, _)| {
                    !loads.missing.contains(key) && !loads.fetching.contains_key(key)
                })
                .map(|((space, _), wanted)| (*space, wanted.file.clone()))
                .collect()
        })?;
        for (space, file) in wanted {
            self.load(space, &file).await?;
        }
        Ok(())
    }

    /// `file-fetch` of `id` in `space`.
    async fn fetch(&mut self, space: SpaceId, id: FileId) -> Result<Fetched, End> {
        let req = self.req();
        self.send(wire::file_fetch(req, space, id.0)).await?;
        Ok(match self.ask(req).await? {
            Answer::FileFetch { url, size, .. } => Fetched::Url(url, size),
            Answer::Error { code, .. } if code == FILE_MISSING => Fetched::Missing,
            Answer::Error { code, .. } if code == FILE_MISMATCH => Fetched::Mismatch,
            Answer::Error { code, .. } => {
                let code_of = match code.as_str() {
                    "not_member" | "removed_member" => ErrorCode::NotMember,
                    _ => ErrorCode::Unavailable,
                };
                Fetched::Refused((code_of, crate::texts::error::stored_file_refused(code)))
            }
            answer => {
                self.answer(space, answer)?;
                Fetched::Refused((
                    ErrorCode::Unavailable,
                    crate::texts::error::stored_file_refused("unknown_error"),
                ))
            }
        })
    }

    /// Downloads `file` of `space` into the store.
    async fn load(&mut self, space: SpaceId, file: &File) -> Result<(), End> {
        let key = (space, file.file_id());
        let (url, size) = match self.fetch(space, file.file_id()).await? {
            Fetched::Url(url, size) => (url, size),
            Fetched::Missing => {
                return with(self.db, |inner| {
                    inner.loads.missing.insert(key);
                });
            }
            Fetched::Mismatch => {
                return with(self.db, |inner| {
                    inner.loads.damaged.insert(key);
                    let failure = damaged(FILE_MISMATCH.to_owned());
                    inner
                        .loads
                        .finish(space, file, Err(failure), Some(FileState::Damaged));
                });
            }
            Fetched::Refused(failure) => {
                return with(self.db, |inner| {
                    inner.loads.finish(space, file, Err(failure), None)
                });
            }
        };
        let reference = file.reference();
        let begun = with(self.db, |inner| {
            let store = inner.files.as_mut()?;
            Some(store.download(space, &reference))
        })?;
        let mut download = match begun {
            Some(Ok(download)) => download,
            Some(Err(StoreError::Here)) => {
                return with(self.db, |inner| {
                    inner
                        .loads
                        .finish(space, file, Ok(()), Some(FileState::Here));
                });
            }
            Some(Err(StoreError::Running)) | None => return Ok(()),
            Some(Err(error @ StoreError::Damaged(_))) => {
                return with(self.db, |inner| {
                    inner.loads.damaged.insert(key);
                    let failure = damaged(error.to_string());
                    inner
                        .loads
                        .finish(space, file, Err(failure), Some(FileState::Damaged));
                });
            }
            Some(Err(error)) => {
                let failure = (ErrorCode::StorageFailed, error.to_string());
                return with(self.db, |inner| {
                    inner.loads.finish(space, file, Err(failure), None)
                });
            }
        };
        let from = download.resume_from();
        with(self.db, |inner| {
            inner.loads.fetching.insert(key, (from, size));
        })?;
        let mut failure: Option<StoreError> = None;
        let mut dropped = false;
        let db = self.db;
        let got = super::super::http::get_from(&url, from, size, &mut |bytes| {
            let pushed = with(db, |inner| {
                let store = inner.files.as_mut().ok_or(StoreError::NotLocal)?;
                download.push(store, bytes)?;
                if let Some((received, _)) = inner.loads.fetching.get_mut(&key) {
                    *received += bytes.len() as u64;
                }
                Ok::<(), StoreError>(())
            });
            match pushed {
                Ok(Ok(())) => true,
                Ok(Err(error)) => {
                    failure = Some(error);
                    false
                }
                Err(_) => {
                    dropped = true;
                    false
                }
            }
        })
        .await;
        if dropped {
            return Err(End::Dropped);
        }
        let finished = match failure {
            Some(error) => Err(error),
            None if got.is_err() => {
                with(self.db, |inner| {
                    inner.loads.fetching.remove(&key);
                })?;
                return Err(lost());
            }
            None => with(self.db, |inner| {
                let crate::db::Inner { files, view, .. } = inner;
                let store = files.as_mut().ok_or(StoreError::NotLocal)?;
                download.finish(store, view)
            })?,
        };
        with(self.db, |inner| match finished {
            Ok(()) => inner
                .loads
                .finish(space, file, Ok(()), Some(FileState::Here)),
            Err(error @ StoreError::Damaged(_)) => {
                inner.loads.damaged.insert(key);
                let failure = damaged(error.to_string());
                inner
                    .loads
                    .finish(space, file, Err(failure), Some(FileState::Damaged));
            }
            Err(error) => {
                inner.loads.fetching.remove(&key);
                let failure = (ErrorCode::StorageFailed, error.to_string());
                inner.loads.finish(space, file, Err(failure), None);
            }
        })
    }
}
