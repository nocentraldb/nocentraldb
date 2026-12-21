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
use ncdb_core::ids::{MemberId as CoreMemberId, SpaceId as CoreSpaceId};
use ncdb_core::sealed_file::FileId;
use tokio::sync::oneshot;

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::handle::Shared;
use crate::id::SpaceId;
use crate::stored_file::{Added, DbFiles, File, FileState, SpaceFiles};

/// How many load events the database keeps for the followers of
/// `db.files().subscribe()` that have not read them yet.
const EVENTS: usize = 4096;

/// A failure as each waiter of one load receives it.
pub(crate) type Failure = (ErrorCode, String);

/// A space and a stored file of its store.
pub(crate) type Key = (CoreSpaceId, FileId);

/// What the member knows of its stored files beyond the store: the files
/// `add` sealed on this handle, the spaces over the quota, its loads, and
/// what waits for them.
pub(crate) struct Loads {
    /// The files `space.files().add` sealed on this handle, and where its
    /// store is registered.
    pub(crate) added: Added,
    /// The spaces of which a file waits on the relay's quota (RFC 0022,
    /// "Pushing when a file waits").
    pub(crate) quota: BTreeSet<CoreSpaceId>,
    /// The files `keep` waits for.
    pub(crate) wanted: BTreeMap<Key, Wanted>,
    /// The URLs `save` waits for.
    pub(crate) urls: Vec<UrlWanted>,
    /// The downloads running: the sealed bytes so far and the sealed size.
    pub(crate) fetching: BTreeMap<Key, (u64, u64)>,
    /// The files the relay answered `file_missing` for: they read
    /// `waiting` until the space's next changes arrive.
    pub(crate) missing: BTreeSet<Key>,
    /// The files whose bytes did not open with their reference, with the
    /// member whose change carried the reference.
    pub(crate) damaged: BTreeMap<Key, CoreMemberId>,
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
    /// Its state after the load: `Here`, or `Damaged` when it failed.
    pub state: FileState,
}

impl Loads {
    /// What the member knows on opening: the files this handle added.
    pub(crate) fn new(added: Added) -> Loads {
        Loads {
            added,
            quota: BTreeSet::new(),
            wanted: BTreeMap::new(),
            urls: Vec::new(),
            fetching: BTreeMap::new(),
            missing: BTreeSet::new(),
            damaged: BTreeMap::new(),
            events: VecDeque::new(),
            first: 0,
        }
    }

    /// The number the next event gets.
    fn next(&self) -> u64 {
        self.first + self.events.len() as u64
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
            self.events.push_back(FileEvent {
                space: SpaceId(space),
                file: file.clone(),
                state,
            });
            if self.events.len() > EVENTS {
                self.events.pop_front();
                self.first += 1;
            }
        }
    }

    /// The file `file` of `space` does not open: it reads damaged, naming
    /// the member whose change carried its reference, or this member when
    /// the read gave none.
    pub(crate) fn damaged(
        &mut self,
        space: CoreSpaceId,
        file: &File,
        me: CoreMemberId,
    ) -> FileState {
        let author = file.author().unwrap_or(me);
        self.damaged.insert((space, file.file_id()), author);
        FileState::Damaged {
            author: crate::MemberId(author),
        }
    }
}

/// The state of `file` of `space` on this member.
pub(crate) fn state(inner: &Inner, space: CoreSpaceId, file: &File) -> FileState {
    let key = (space, file.file_id());
    if let Some(author) = inner.loads.damaged.get(&key) {
        return FileState::Damaged {
            author: crate::MemberId(*author),
        };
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
            received: (*received).min(file.size()),
            size: file.size(),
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

/// How many load events the database recorded, which
/// [`DbFiles::subscribe`] follows.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Count(u64);

impl crate::sync::Same for Count {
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

fn not_written(error: std::io::Error) -> Error {
    Error::new(
        ErrorCode::StorageFailed,
        crate::texts::error::stored_file_not_written(error),
    )
}

impl SpaceFiles<'_> {
    /// Loads the file if this device does not hold it, and resolves once
    /// it is local; the SDK never deletes it on its own then. While the
    /// relay does not hold the file it reads `Waiting`, and `keep` waits
    /// on; offline it waits for the connection. A file whose bytes do not
    /// open with its reference is `FileDamaged`, and a database opened
    /// without a relay answers `Unavailable` for a file it does not hold.
    pub async fn keep(&self, file: &File) -> Result<(), Error> {
        let space = self.space.id().0;
        let wait = {
            let mut inner = lock(self.space.inner());
            crate::stored_file::held_here_with_store(&mut inner, space, file)?;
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
        crate::stored_file::held_here_with_store(&mut inner, space, file)?;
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
        let local = {
            let mut inner = lock(self.space.inner());
            crate::stored_file::held_here_with_store(&mut inner, space, file)?;
            state(&inner, space, file) == FileState::Here
        };
        if local {
            let mut reader = self.reader(file).await?;
            std::io::copy(&mut reader, &mut sink).map_err(|error| match error.kind() {
                std::io::ErrorKind::InvalidData => {
                    Error::new(ErrorCode::FileDamaged, error.to_string())
                }
                _ => not_written(error),
            })?;
            return sink.flush().map_err(not_written);
        }
        let wait = {
            let mut inner = lock(self.space.inner());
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
                    failure = Some(damaged(stopped.damaged));
                    return false;
                }
            };
            match sink.write_all(&verified.file) {
                Ok(()) => true,
                Err(error) => {
                    failure = Some(not_written(error));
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
        sink.flush().map_err(not_written)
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
        let counts = crate::sync::follow(&inner, |inner: &Inner| Count(inner.loads.next()));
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

impl<C: Stream<Item = Count>> Stream for Events<C> {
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
