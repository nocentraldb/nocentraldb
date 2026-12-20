//! Loading stored files on demand (RFC 0022, "Loading on demand", "What
//! the app's cache needs", "What a member sees before the bytes arrive";
//! NOC-853): `keep` loads a file this device does not hold and resolves
//! once it is local, `release` deletes the local copy, `save` writes a
//! file's bytes to a sink without keeping them, `subscribe` follows one
//! file's state, and `db.files().subscribe()` reports each load that
//! finishes or fails. The session does the relay's part
//! (`sync::session::loads`): it asks `file-fetch` for a URL, downloads the
//! sealed bytes, resuming a `.part` from its last chunk that verified, and
//! hands them to the store.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Write;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;
use ncdb_core::file_download::Download;
use ncdb_core::file_store::Local;
use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::sealed_file::FileId;
use tokio::sync::oneshot;

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::handle::Shared;
use crate::id::SpaceId;
use crate::stored_file::{DbFiles, File, FileState, SpaceFiles};

/// How many load events the database keeps for the followers of
/// `db.files().subscribe()` that have not read them yet.
const EVENTS: usize = 4096;

/// A failure as each waiter of one load receives it.
pub(crate) type Failure = (ErrorCode, String);

/// What the member knows of its loads, and what waits for one.
#[derive(Default)]
pub(crate) struct Loads {
    /// The files `keep` waits for, by space and file id.
    pub(crate) wanted: BTreeMap<(CoreSpaceId, FileId), Wanted>,
    /// The URLs `save` waits for.
    pub(crate) urls: Vec<UrlWanted>,
    /// The downloads running: the sealed bytes so far and the sealed size.
    pub(crate) fetching: BTreeMap<(CoreSpaceId, FileId), (u64, u64)>,
    /// The files the relay answered `file_missing` for: they read
    /// `waiting` until the space's next changes arrive.
    pub(crate) missing: BTreeSet<(CoreSpaceId, FileId)>,
    /// The files whose bytes did not open with their reference.
    pub(crate) damaged: BTreeSet<(CoreSpaceId, FileId)>,
    /// The stored files `space.files().add` sealed on this open that no
    /// write set yet: they are deleted when the database closes (RFC 0022,
    /// "Writing").
    pub(crate) unset: BTreeSet<(CoreSpaceId, FileId)>,
    /// The spaces whose last file upload the relay refused for the quota
    /// (RFC 0022, "Pushing when a file waits").
    pub(crate) quota: BTreeSet<CoreSpaceId>,
    events: VecDeque<FileEvent>,
    /// The number of the first event `events` holds.
    first: u64,
}

/// A file `keep` waits for, and each `keep` that waits.
pub(crate) struct Wanted {
    pub(crate) file: File,
    pub(crate) waiters: Vec<oneshot::Sender<Result<(), Failure>>>,
}

/// A URL `save` waits for.
pub(crate) struct UrlWanted {
    pub(crate) space: CoreSpaceId,
    pub(crate) id: FileId,
    pub(crate) reply: oneshot::Sender<Result<(String, u64), Failure>>,
}

/// A load that finished or failed, from [`DbFiles::subscribe`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FileEvent {
    /// The space whose store holds the file.
    pub space: SpaceId,
    /// The file.
    pub file: File,
    /// Its state after the load: `here`, or `damaged` when it failed.
    pub state: FileState,
}

impl Loads {
    /// The number the next event gets.
    fn next(&self) -> u64 {
        self.first + self.events.len() as u64
    }

    /// Records `event` for the followers.
    fn push(&mut self, event: FileEvent) {
        self.events.push_back(event);
        if self.events.len() > EVENTS {
            self.events.pop_front();
            self.first += 1;
        }
    }

    /// Ends the load of `file` of `space`: every `keep` that waits for it
    /// receives `result`, and the followers its new state.
    pub(crate) fn finish(
        &mut self,
        space: CoreSpaceId,
        file: &File,
        result: Result<(), Failure>,
        state: Option<FileState>,
    ) {
        let key = (space, file.file_id());
        self.fetching.remove(&key);
        if let Some(wanted) = self.wanted.remove(&key) {
            for waiter in wanted.waiters {
                let _ = waiter.send(result.clone());
            }
        }
        if let Some(state) = state {
            self.push(FileEvent {
                space: SpaceId(space),
                file: file.clone(),
                state,
            });
        }
    }
}

/// The state of `file` of `space` on this member.
pub(crate) fn state(inner: &Inner, space: CoreSpaceId, file: &File) -> FileState {
    let key = (space, file.file_id());
    if inner.loads.damaged.contains(&key) {
        return FileState::Damaged;
    }
    let local = inner
        .files
        .as_ref()
        .and_then(|store| store.local(space, file.file_id()).ok());
    if local == Some(Local::Here) {
        return FileState::Here;
    }
    if let Some((received, _)) = inner.loads.fetching.get(&key) {
        return FileState::Fetching {
            received: *received,
            size: file.size,
        };
    }
    match inner.loads.missing.contains(&key) {
        true => FileState::Waiting,
        false => FileState::Remote,
    }
}

impl crate::sync::Same for FileState {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

impl crate::sync::Same for u64 {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

fn failed((code, message): Failure) -> Error {
    Error::new(code, message)
}

fn closed() -> Error {
    Error::new(
        ErrorCode::Unavailable,
        crate::texts::error::STORED_FILE_CLOSED,
    )
}

/// `Unavailable` on a database that syncs with no relay.
fn relay(inner: &Inner) -> Result<(), Error> {
    match inner.sync {
        Some(_) => Ok(()),
        None => Err(Error::new(
            ErrorCode::Unavailable,
            crate::texts::error::STORED_FILE_NEEDS_RELAY,
        )),
    }
}

impl SpaceFiles<'_> {
    /// Loads the file if this device does not hold it, and resolves once
    /// it is local; the SDK never deletes it on its own then. While the
    /// relay does not hold the file it reads `waiting`, and `keep` waits
    /// on; offline it waits for the connection. A file whose bytes do not
    /// open with its reference is `FileDamaged`, and a database opened
    /// without a relay answers `Unavailable` for a file it does not hold.
    pub async fn keep(&self, file: &File) -> Result<(), Error> {
        let space = self.space.id().0;
        let wait = {
            let mut inner = lock(self.space.inner());
            crate::stored_file::has_store(&mut inner)?;
            if state(&inner, space, file) == FileState::Here {
                return Ok(());
            }
            relay(&inner)?;
            let (sender, receiver) = oneshot::channel();
            let key = (space, file.file_id());
            inner.loads.damaged.remove(&key);
            inner
                .loads
                .wanted
                .entry(key)
                .or_insert_with(|| Wanted {
                    file: file.clone(),
                    waiters: Vec::new(),
                })
                .waiters
                .push(sender);
            inner.status.notify();
            crate::sync::wake(&inner);
            receiver
        };
        match wait.await {
            Ok(result) => result.map_err(failed),
            Err(_) => Err(closed()),
        }
    }

    /// Deletes this device's copy of the file; the reference and every
    /// other field stay, and `keep` loads the file again. A file whose
    /// upload the relay has not committed is `NotAllowed`: its copy is the
    /// only one (pm, 2026-12-20, NOC-853). A file this device does not
    /// hold is no error.
    pub async fn release(&self, file: &File) -> Result<(), Error> {
        let space = self.space.id().0;
        let mut inner = lock(self.space.inner());
        let record = inner
            .view
            .stored_file(space, file.file_id())
            .map_err(crate::error::storage)?;
        match record {
            Some(record) if !record.committed => Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::STORED_FILE_UPLOAD_OPEN,
            )),
            Some(_) => {
                crate::stored_file::remove(&mut inner, space, file.file_id())?;
                inner.status.notify();
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Writes the file's bytes to `sink`, checked chunk by chunk, without
    /// keeping them: from the store when the file is local, otherwise
    /// downloaded from the relay, as an export that reads many files in
    /// turn needs. A chunk that does not open stops it with
    /// `FileDamaged`, after `sink` took the chunks before.
    pub async fn save(&self, file: &File, mut sink: impl Write) -> Result<(), Error> {
        let space = self.space.id().0;
        let wait = {
            let mut inner = lock(self.space.inner());
            crate::stored_file::has_store(&mut inner)?;
            if state(&inner, space, file) == FileState::Here {
                return crate::stored_file::open_into(&mut inner, space, file, &mut sink);
            }
            relay(&inner)?;
            let (sender, receiver) = oneshot::channel();
            inner.loads.urls.push(UrlWanted {
                space,
                id: file.file_id(),
                reply: sender,
            });
            crate::sync::wake(&inner);
            receiver
        };
        let (url, size) = match wait.await {
            Ok(result) => result.map_err(failed)?,
            Err(_) => return Err(closed()),
        };
        let reference = file.reference();
        let damaged = |error: ncdb_core::sealed_file::Damaged| {
            Error::new(ErrorCode::FileDamaged, error.to_string())
        };
        let mut download =
            Download::new(&reference.key, reference.id, reference.size).map_err(damaged)?;
        let mut failure: Option<Error> = None;
        let got = crate::sync::get_file(&url, 0, size, &mut |bytes| {
            let verified = match download.push(bytes) {
                Ok(verified) => verified,
                Err(stopped) => {
                    // The chunks before the damage verified.
                    let _ = sink.write_all(&stopped.verified.file);
                    failure = Some(Error::new(
                        ErrorCode::FileDamaged,
                        stopped.damaged.to_string(),
                    ));
                    return false;
                }
            };
            match sink.write_all(&verified.file) {
                Ok(()) => true,
                Err(error) => {
                    failure = Some(Error::new(
                        ErrorCode::StorageFailed,
                        crate::texts::error::stored_file_not_written(error),
                    ));
                    false
                }
            }
        })
        .await;
        if let Some(failure) = failure {
            return Err(failure);
        }
        if got.is_err() {
            return Err(Error::new(
                ErrorCode::Unavailable,
                crate::texts::error::stored_file_refused("download"),
            ));
        }
        download.finish().map_err(damaged)?;
        sink.flush().map_err(|error| {
            Error::new(
                ErrorCode::StorageFailed,
                crate::texts::error::stored_file_not_written(error),
            )
        })
    }

    /// Follows the file's state on this member: the stream yields it at
    /// once, and again whenever it changes. Dropping the stream stops it.
    pub fn subscribe(&self, file: &File) -> impl Stream<Item = FileState> + Unpin + use<> {
        let space = self.space.id().0;
        let file = file.clone();
        crate::sync::follow(self.space.inner(), move |inner: &Inner| {
            state(inner, space, &file)
        })
    }
}

impl DbFiles<'_> {
    /// Reports each load of a stored file that finishes or fails from now
    /// on, in every space, with the file's new state. Dropping the stream
    /// stops it.
    pub fn subscribe(&self) -> impl Stream<Item = FileEvent> + Unpin + use<> {
        let inner = self.db.inner.clone();
        let next = lock(&inner).loads.next();
        let counts = crate::sync::follow(&inner, |inner: &Inner| inner.loads.next());
        Events {
            inner,
            counts: Box::pin(counts),
            next,
            ready: VecDeque::new(),
        }
    }
}

/// The stream of [`DbFiles::subscribe`].
struct Events<C> {
    inner: Shared,
    counts: Pin<Box<C>>,
    next: u64,
    ready: VecDeque<FileEvent>,
}

impl<C: Stream<Item = u64>> Stream for Events<C> {
    type Item = FileEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<FileEvent>> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Poll::Ready(Some(event));
            }
            match self.counts.as_mut().poll_next(cx) {
                Poll::Ready(Some(_)) => {
                    let inner = lock(&self.inner);
                    let loads = &inner.loads;
                    let from = self.next.max(loads.first);
                    let new: Vec<FileEvent> = loads
                        .events
                        .iter()
                        .skip(usize::try_from(from - loads.first).unwrap_or(usize::MAX))
                        .cloned()
                        .collect();
                    let next = loads.next();
                    drop(inner);
                    self.next = next;
                    self.ready.extend(new);
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}
