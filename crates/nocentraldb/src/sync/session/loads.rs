//! Stored files on the way down (RFC 0022, "Loading on demand"; RFC 0007,
//! "Stored files"; NOC-853): the session serves the loads `keep` and
//! `save` wait for (`crate::file_loads`). For `save` it asks `file-fetch`
//! for a URL and hands it over. For `keep` it first takes the download
//! over, in the store and with the download's lock across processes, then
//! asks `file-fetch` for a URL, and downloads the sealed bytes into the
//! store beside the session, at most [`AT_ONCE`] files at a time, so
//! pushes, live messages and pings go on meanwhile. A download resumes from
//! the first chunk of a `.part` that did not verify on.
//!
//! What becomes of a load that does not finish (pm, 2026-12-21, NOC-853):
//! a file the relay does not hold, a URL that answers another status or
//! another length, and a size the relay gives that the reference does not
//! seal to read `waiting`, and the file is tried again after a wait of its
//! own; a short break of the network resumes within the download, and only
//! after a few breaks does the file wait as well. A chunk that does not
//! open makes the file `damaged`. Every load that ends is reported.

use std::sync::{Mutex, Weak};
use std::time::Duration;

use ncdb_core::file_store::{StoreDownload, StoreError};
use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::{CHUNK, CHUNK_OVERHEAD, FileId, HEADER_LEN, Layout};

use super::super::http::Failed;
use super::super::time;
use super::super::transport::Transport;
use super::super::wire::{self, Answer};
use super::{End, Session, with};
use crate::db::Inner;
use crate::error::ErrorCode;
use crate::file_loads::Failure;
use crate::stored_file::File;

#[path = "adds.rs"]
mod adds;
#[path = "copies.rs"]
mod copies;

/// How many files download at once.
const AT_ONCE: usize = 2;

/// How many breaks of the network a download resumes from before the file
/// waits.
const BREAKS: u32 = 3;

/// What `file-fetch` gave.
enum Fetched {
    Url(String, u64),
    Missing,
    Mismatch,
    /// A refusal, with the relay's code.
    Refused(Failure, String),
}

/// What a download got from the store when it began.
enum Begun {
    Download(Box<StoreDownload>, Option<crate::stored_file::PartLock>),
    Here,
    Running,
    Failed(StoreError),
}

impl<T: Transport> Session<'_, T> {
    /// Serves every load that waits: the URLs `save` asks for, and the
    /// files `keep` waits for whose wait ended, as many as may run.
    pub(super) async fn load_files(&mut self) -> Result<(), End> {
        // The copies a move waits for, and the asks of a large add.
        self.copy_files().await?;
        self.add_files().await?;
        if !self.files.loads_seen {
            // A new connection asks again for every file that waits.
            self.files.loads_seen = true;
            with(self.db, |inner| inner.loads.reconnected())?;
        }
        let urls = with(self.db, |inner| std::mem::take(&mut inner.loads.urls))?;
        for wanted in urls {
            let answer = match self.fetch(wanted.space, wanted.id).await? {
                Fetched::Url(url, size) => Ok((url, size)),
                Fetched::Missing => Err((
                    ErrorCode::Unavailable,
                    crate::texts::error::stored_file_refused("file_missing"),
                )),
                Fetched::Mismatch => Err((
                    ErrorCode::FileDamaged,
                    crate::texts::error::stored_file_refused("file_mismatch"),
                )),
                Fetched::Refused(failure, _) => Err(failure),
            };
            let _ = wanted.reply.send(answer);
        }
        // Under `FilePolicy::All`, every file the spaces refer to.
        with(self.db, crate::file_loads::Loads::want_all)?;
        let due = with(self.db, |inner| {
            inner.loads.due(time::Instant::now(), AT_ONCE)
        })?;
        for (space, file) in due {
            self.load(space, file).await?;
        }
        Ok(())
    }

    /// `file-fetch` of `id` in `space`.
    async fn fetch(&mut self, space: SpaceId, id: FileId) -> Result<Fetched, End> {
        #[cfg(test)]
        with(self.db, |inner| {
            *inner.loads.fetched.entry((space, id)).or_default() += 1;
        })?;
        let req = self.req();
        self.send(wire::file_fetch(req, space, id.0)).await?;
        Ok(match self.ask(req).await? {
            Answer::FileFetch { url, size, .. } => Fetched::Url(url, size),
            Answer::Error { code, .. } if code == "file_missing" => Fetched::Missing,
            Answer::Error { code, .. } if code == "file_mismatch" => Fetched::Mismatch,
            Answer::Error { code, .. } => {
                let code_of = match code.as_str() {
                    "not_member" | "removed_member" => ErrorCode::NotMember,
                    _ => ErrorCode::Unavailable,
                };
                let text = crate::texts::error::stored_file_refused(&code);
                Fetched::Refused((code_of, text), code)
            }
            answer => {
                self.answer(space, answer)?;
                Fetched::Refused(
                    (
                        ErrorCode::Unavailable,
                        crate::texts::error::stored_file_refused("unknown_error"),
                    ),
                    "unknown_error".to_owned(),
                )
            }
        })
    }

    /// Takes the download of `file` of `space` over, asks for its URL and
    /// starts it beside the session.
    async fn load(&mut self, space: SpaceId, file: File) -> Result<(), End> {
        // In a browser the download's files are opened first; one that
        // cannot be opened now waits.
        let prepared = match self.db.upgrade() {
            Some(db) => {
                crate::stored_file::prepare(
                    &db,
                    crate::stored_file::names_of(space, file.file_id()),
                )
                .await
            }
            None => return Err(End::Dropped),
        };
        let Ok(prepared) = prepared else {
            return with(self.db, |inner| inner.loads.later(space, &file, true));
        };
        let (download, lock) = match with(self.db, |inner| begin(inner, space, &file))? {
            Begun::Download(download, lock) => (download, lock),
            Begun::Here => {
                return with(self.db, |inner| inner.loads.loaded(space, &file));
            }
            // Another handle or process loads it: this one looks again
            // shortly.
            Begun::Running => {
                return with(self.db, |inner| inner.loads.later(space, &file, false));
            }
            Begun::Failed(error) => {
                return with(self.db, |inner| failed(inner, space, &file, error));
            }
        };
        let (url, size) = match self.fetch(space, file.file_id()).await? {
            Fetched::Url(url, size) => (url, size),
            Fetched::Missing => {
                return with(self.db, |inner| inner.loads.later(space, &file, true));
            }
            Fetched::Mismatch => {
                return with(self.db, |inner| {
                    damaged(inner, space, &file, "file_mismatch".to_owned())
                });
            }
            Fetched::Refused(failure, code) => {
                return with(self.db, |inner| {
                    refused(inner, space, &file, failure, Some(&code))
                });
            }
        };
        // A size the reference does not seal to is the relay's error: the
        // file waits, and the `.part` stays.
        let sealed = Layout::of(file.size()).map(|layout| layout.sealed_size());
        if sealed != Some(size) {
            return with(self.db, |inner| inner.loads.later(space, &file, true));
        }
        let key = (space, file.file_id());
        with(self.db, |inner| inner.loads.running.insert(key))?;
        // The download's place among those running goes with it, however
        // it ends, even if it never starts.
        let running = Running(self.db.clone(), key);
        // Its `.part` is made now, so that the chunks go through its handle.
        let part = ncdb_core::file_store::layout::part(space, file.file_id());
        if prepared.create(&part).await.is_err() {
            return with(self.db, |inner| inner.loads.later(space, &file, true));
        }
        spawn(download_file(
            running, file, url, size, *download, lock, prepared,
        ));
        Ok(())
    }
}

/// Takes the download of `file` of `space` over: in the store, and with
/// the download's lock where the store lies on disk.
fn begin(inner: &mut Inner, space: SpaceId, file: &File) -> Begun {
    let lock = match inner.loads.added.database() {
        #[cfg(not(target_arch = "wasm32"))]
        Some(database) => {
            match crate::stored_file::PartLock::take(&database, space, file.file_id()) {
                Ok(Some(lock)) => Some(lock),
                Ok(None) => return Begun::Running,
                Err(error) => return Begun::Failed(StoreError::Io(error)),
            }
        }
        _ => None,
    };
    let Some(store) = inner.files.as_mut() else {
        return Begun::Failed(StoreError::NotLocal);
    };
    match store.download(space, &file.reference()) {
        Ok(download) => Begun::Download(Box::new(download), lock),
        Err(StoreError::Here) => {
            // The file is whole: its lock file goes, the lock still held.
            match lock.map(crate::stored_file::PartLock::remove) {
                Some(Err(error)) => Begun::Failed(StoreError::Io(error)),
                _ => Begun::Here,
            }
        }
        Err(StoreError::Running) => Begun::Running,
        Err(error) => Begun::Failed(error),
    }
}

/// The file's bytes before `sealed` bytes of its sealed form: those of the
/// chunks wholly before it.
fn plain(file: &File, sealed: u64) -> u64 {
    let chunks = sealed.saturating_sub(HEADER_LEN as u64) / (CHUNK + CHUNK_OVERHEAD) as u64;
    (chunks * CHUNK as u64).min(file.size())
}

/// Ends the load of `file` of `space` on `error` from the store.
fn failed(inner: &mut Inner, space: SpaceId, file: &File, error: StoreError) {
    match error {
        StoreError::Damaged(_) => damaged(inner, space, file, error.to_string()),
        error => {
            let failure = (ErrorCode::StorageFailed, error.to_string());
            refused(inner, space, file, failure, None);
        }
    }
}

/// Ends the load of `file` of `space` on the relay's refusal `code`, or a
/// failure of the store: each `keep` that waits receives `failure`. A load
/// nothing waits for, under `FilePolicy::All`, never repeats without end
/// (pm, 2026-12-21, NOC-853): after `not_member` or `removed_member` its
/// space is left out until the relay answers `added`; anything else waits
/// a backoff of its own, as a file that waits does.
fn refused(inner: &mut Inner, space: SpaceId, file: &File, failure: Failure, code: Option<&str>) {
    if !inner.loads.background((space, file.file_id())) {
        return inner.loads.refused(space, file, failure);
    }
    match code {
        Some("not_member" | "removed_member") => {
            inner.loads.left_out.insert(space);
            inner.loads.refused(space, file, failure);
        }
        _ => inner.loads.later(space, file, true),
    }
}

/// Ends the load of `file` of `space` as damaged, naming the member who
/// wrote it into the space, as the view's references give it (pm,
/// 2026-12-21, NOC-853).
fn damaged(inner: &mut Inner, space: SpaceId, file: &File, message: String) {
    match inner.view.file_author(space, file.file_id()) {
        Ok(author) => inner.loads.damaged(space, file, author, message),
        // The view failed: no writer is known, which is no fault of the
        // file's (pm, 2026-12-22).
        Err(error) => {
            let failure = (
                ErrorCode::StorageFailed,
                crate::texts::error::view_failed(error),
            );
            inner.loads.refused(space, file, failure);
        }
    }
}

/// Downloads the file of `running` from `url` into the store, beside the
/// session, holding `lock` until it ends; once the file is whole, the lock
/// file goes, the lock still held.
async fn download_file(
    running: Running,
    file: File,
    url: String,
    size: u64,
    mut download: StoreDownload,
    lock: Option<crate::stored_file::PartLock>,
    prepared: crate::stored_file::Prepared,
) {
    let db = running.0.clone();
    let key = running.1;
    let space = key.0;
    let mut breaks = 0;
    loop {
        let from = download.resume_from();
        let set = with(&db, |inner| {
            inner
                .loads
                .fetching
                .insert(key, (plain(&file, from), file.size()));
        });
        if set.is_err() {
            return;
        }
        let mut failure: Option<StoreError> = None;
        let mut held: Option<ncdb_core::file_store::Hold> = None;
        let mut gone = false;
        let got = super::super::get_file(&url, from, size, &mut |bytes| {
            let pushed = with(&db, |inner| {
                let store = inner.files.as_mut().ok_or(StoreError::NotLocal)?;
                let plain = download.push(store, bytes)?;
                if let Some((received, _)) = inner.loads.fetching.get_mut(&key) {
                    *received = (*received + plain.len() as u64).min(file.size());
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
                    gone = true;
                    false
                }
            }
        })
        .await;
        if gone {
            return;
        }
        let ended = match (failure, got) {
            (Some(error), _) => Err(error),
            // The file is held from the tidying from its row until its
            // rename settles below.
            (None, Ok(())) => with(&db, |inner| {
                let Inner { files, view, .. } = inner;
                let store = files.as_mut().ok_or(StoreError::NotLocal)?;
                held = Some(store.hold(space, file.file_id()));
                download.finish(store, view)
            })
            .unwrap_or(Err(StoreError::NotLocal)),
            // A short break resumes within the download, from the chunks
            // that verified.
            (None, Err(Failed::Network)) if breaks < BREAKS => {
                breaks += 1;
                drop(download);
                time::sleep(Duration::from_millis(100 << breaks)).await;
                match with(&db, |inner| begin_again(inner, space, &file)) {
                    Ok(Some(again)) => {
                        download = again;
                        continue;
                    }
                    _ => {
                        let _ = with(&db, |inner| inner.loads.later(space, &file, true));
                        return;
                    }
                }
            }
            // Another status, another length, or breaks that go on: the
            // file waits, and is tried again after a wait of its own.
            (None, Err(_)) => {
                let _ = with(&db, |inner| inner.loads.later(space, &file, true));
                return;
            }
        };
        // The `.part` takes the file's name before the load is reported.
        let ended = match (ended, prepared.settle().await) {
            (Ok(()), Err(_)) => Err(StoreError::NotLocal),
            (ended, _) => ended,
        };
        drop(held.take());
        let ended = match (ended, lock) {
            (Ok(()), Some(lock)) => lock.remove().map_err(StoreError::Io),
            (ended, _) => ended,
        };
        let _ = with(&db, |inner| match ended {
            Ok(()) => inner.loads.loaded(space, &file),
            Err(error) => failed(inner, space, &file, error),
        });
        return;
    }
}

/// The download of `file` of `space` again, after a break, from what its
/// `.part` holds.
fn begin_again(inner: &mut Inner, space: SpaceId, file: &File) -> Option<StoreDownload> {
    inner
        .files
        .as_mut()?
        .download(space, &file.reference())
        .ok()
}

/// A running download's place: it leaves with the download and wakes the
/// session, which starts the next.
struct Running(Weak<Mutex<Inner>>, (SpaceId, FileId));

impl Drop for Running {
    fn drop(&mut self) {
        // Also while syncing pauses, which `with` refuses.
        let Some(inner) = self.0.upgrade() else {
            return;
        };
        let mut inner = crate::db::lock(&inner);
        inner.loads.running.remove(&self.1);
        inner.loads.fetching.remove(&self.1);
        super::super::wake(&inner);
    }
}

/// Runs `future` beside the session.
#[cfg(not(target_arch = "wasm32"))]
fn spawn(future: impl std::future::Future<Output = ()> + Send + 'static) {
    tokio::spawn(future);
}

/// Runs `future` beside the session.
#[cfg(target_arch = "wasm32")]
fn spawn(future: impl std::future::Future<Output = ()> + 'static) {
    wasm_bindgen_futures::spawn_local(future);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "loads_tests.rs"]
mod tests;
