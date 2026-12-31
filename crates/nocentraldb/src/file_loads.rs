//! Loading stored files on demand (RFC 0022, "Loading on demand", "What
//! the app's cache needs", "What a member sees before the bytes arrive";
//! NOC-853): `keep` loads a file this device does not hold and resolves
//! once it is local, `release` deletes the local copy, `save` writes a
//! file's bytes to a sink without keeping them, `subscribe` follows one
//! file's state, and `db.files().subscribe()` reports each load that
//! finishes or fails. The session does the relay's part
//! (`sync::session::loads`): it asks `file-fetch` for a URL, downloads the
//! sealed bytes, resuming a `.part` from its last chunk that verified, and
//! hands them to the store. Under `FilePolicy::All` every file the spaces
//! refer to is loaded the same way, with nothing waiting for it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Write;
use std::time::Duration;

use futures_core::Stream;
use ncdb_core::file_download::Download;
use ncdb_core::file_store::Local;
use ncdb_core::ids::SpaceId as CoreSpaceId;
use ncdb_core::sealed_file::FileId;
use tokio::sync::oneshot;

use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::id::SpaceId;
use crate::stored_file::{Added, File, FileState, SpaceFiles};
use crate::sync::time::Instant;

mod events;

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
    /// The copies a move waits for.
    pub(crate) copies: Vec<crate::file_copies::CopyWanted>,
    /// The asks of the adds above a browser's cache limit, which the
    /// session serves (`file_adds`).
    pub(crate) adds: Vec<crate::file_adds::AddWanted>,
    /// What a test sets for the copies: whether the session holds them,
    /// the relay's code it answers in the relay's place, and how many it
    /// asked for.
    #[cfg(test)]
    pub(crate) copy_test: crate::file_copies::CopyTest,
    /// What a test sets for a push: whether it stops once its stored files
    /// went up, before any change, and how many it stopped (NOC-1097).
    #[cfg(test)]
    pub(crate) push_test: PushTest,
    /// The downloads running beside the session.
    pub(crate) running: BTreeSet<Key>,
    /// The downloads running: the file's bytes so far and its size.
    pub(crate) fetching: BTreeMap<Key, (u64, u64)>,
    /// The files that read `waiting`: the relay did not hold them, or
    /// their load failed on the way.
    pub(crate) missing: BTreeSet<Key>,
    /// When each file whose load did not finish is tried again, and the
    /// wait that led there.
    retry: BTreeMap<Key, (Instant, Duration)>,
    /// Which stored files the database keeps.
    pub(crate) policy: crate::FilePolicy,
    /// The largest stored file the database keeps, in a browser
    /// (`OpenOptions::file_cache_limit`).
    pub(crate) cache_limit: Option<u64>,
    /// How many times the session asked `file-fetch` for each file, which
    /// a test counts.
    #[cfg(test)]
    pub(crate) fetched: BTreeMap<Key, u32>,
    /// Where the files the spaces refer to are looked at again, under
    /// [`FilePolicy::All`](crate::FilePolicy::All).
    pub(crate) look: Look,
    /// The spaces left out under `FilePolicy::All`: the relay answered
    /// `not_member` or `removed_member` for one of their files, until it
    /// answers `added` for the space (pm, 2026-12-21, NOC-853).
    pub(crate) left_out: BTreeSet<CoreSpaceId>,
    /// The person keys each space's personal fields opened with when its
    /// references were last looked at.
    opened: BTreeMap<CoreSpaceId, BTreeSet<[u8; 16]>>,
    events: VecDeque<FileEvent>,
    /// The number of the first event `events` holds.
    first: u64,
}

/// Where the files the spaces refer to are looked at again: every space,
/// on opening and on a new connection, and otherwise the spaces with new
/// changes, a local write, new person keys or a `release`.
#[derive(Default)]
pub(crate) struct Look {
    pub(crate) all: bool,
    pub(crate) spaces: BTreeSet<CoreSpaceId>,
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

/// A load that finished or failed, from
/// [`crate::stored_file::DbFiles::subscribe`].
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
    pub(crate) fn new(added: Added, policy: crate::FilePolicy, cache_limit: Option<u64>) -> Loads {
        Loads {
            added,
            quota: BTreeSet::new(),
            wanted: BTreeMap::new(),
            urls: Vec::new(),
            copies: Vec::new(),
            adds: Vec::new(),
            #[cfg(test)]
            copy_test: Default::default(),
            #[cfg(test)]
            push_test: Default::default(),
            running: BTreeSet::new(),
            fetching: BTreeMap::new(),
            missing: BTreeSet::new(),
            retry: BTreeMap::new(),
            policy,
            cache_limit,
            #[cfg(test)]
            fetched: BTreeMap::new(),
            look: Look {
                all: true,
                spaces: BTreeSet::new(),
            },
            left_out: BTreeSet::new(),
            opened: BTreeMap::new(),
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
    fn finish(
        &mut self,
        space: CoreSpaceId,
        file: &File,
        result: Result<(), Failure>,
        state: FileState,
    ) {
        let key = (space, file.file_id());
        self.fetching.remove(&key);
        self.retry.remove(&key);
        if let Some(wanted) = self.wanted.remove(&key) {
            for waiter in wanted.waiters {
                let _ = waiter.send(result.clone());
            }
        }
        self.event(space, file, state);
    }

    fn event(&mut self, space: CoreSpaceId, file: &File, state: FileState) {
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

    /// The file `file` of `space` is local.
    pub(crate) fn loaded(&mut self, space: CoreSpaceId, file: &File) {
        self.missing.remove(&(space, file.file_id()));
        self.finish(space, file, Ok(()), FileState::Here);
    }

    /// The load of `file` of `space` failed for good: each `keep` receives
    /// `failure`.
    pub(crate) fn refused(&mut self, space: CoreSpaceId, file: &File, failure: Failure) {
        let key = (space, file.file_id());
        let state = match self.missing.contains(&key) {
            true => FileState::Waiting,
            false => FileState::Remote,
        };
        self.finish(space, file, Err(failure), state);
    }

    /// The load of `file` of `space` did not finish: it is tried again
    /// after a wait that doubles. A file that `waits` reads `Waiting` till
    /// then; one another handle or process loads is looked at again soon.
    pub(crate) fn later(&mut self, space: CoreSpaceId, file: &File, waits: bool) {
        let key = (space, file.file_id());
        self.fetching.remove(&key);
        let longest = match waits {
            true => crate::sync::LONGEST_WAIT,
            false => Duration::from_secs(2),
        };
        let wait = self
            .retry
            .get(&key)
            .map_or(crate::sync::FIRST_WAIT, |(_, wait)| {
                (*wait * 2).min(longest)
            });
        self.retry.insert(key, (Instant::now() + wait, wait));
        if waits && self.missing.insert(key) {
            self.event(space, file, FileState::Waiting);
        }
    }

    /// The bytes of `file` of `space` do not open: it reads damaged in
    /// every handle of this process until the next `keep`, naming
    /// `author`, the member who wrote it into the space, as the view's
    /// references give it. A file no reference names is an error of the
    /// SDK, never another name.
    pub(crate) fn damaged(
        &mut self,
        space: CoreSpaceId,
        file: &File,
        author: Option<ncdb_core::ids::MemberId>,
        message: String,
    ) {
        let key = (space, file.file_id());
        let Some(author) = author else {
            let failure = (
                ErrorCode::StorageFailed,
                crate::texts::error::STORED_FILE_NO_WRITER.to_owned(),
            );
            return self.refused(space, file, failure);
        };
        self.added.damaged(|damaged| damaged.insert(key, author));
        let state = FileState::Damaged {
            author: crate::MemberId(author),
        };
        self.finish(space, file, Err((ErrorCode::FileDamaged, message)), state);
    }

    /// New changes of `space` arrived, which may name a file the relay did
    /// not hold: each file of it that waits is asked for again now.
    pub(crate) fn asked_again(&mut self, space: CoreSpaceId) {
        let again: Vec<Key> = self
            .missing
            .iter()
            .filter(|(of, _)| *of == space)
            .copied()
            .collect();
        for key in again {
            self.missing.remove(&key);
            self.retry.remove(&key);
        }
        self.look.spaces.insert(space);
    }

    /// A new connection: every file that waits is asked for again now.
    pub(crate) fn reconnected(&mut self) {
        self.retry.clear();
        self.look.all = true;
    }

    /// Under [`FilePolicy::All`](crate::FilePolicy::All), where they are
    /// to be looked at again: each file the spaces refer to that this
    /// device does not hold, that no load waits for, that did not read
    /// damaged and whose space is not left out, becomes a load that nothing
    /// waits for. An object whose field does not read is skipped, and
    /// tried again at the next look at its space (pm, 2026-12-21).
    pub(crate) fn want_all(inner: &mut Inner) {
        if inner.loads.policy != crate::FilePolicy::All {
            return;
        }
        // A space whose personal fields opened with other keys.
        for (space, state) in &inner.spaces {
            if inner.loads.opened.get(space) != Some(&state.opened) {
                inner.loads.opened.insert(*space, state.opened.clone());
                inner.loads.look.spaces.insert(*space);
            }
        }
        let look = std::mem::take(&mut inner.loads.look);
        let referenced = match look.all {
            true => inner.view.referenced_files_not_held(),
            false => look
                .spaces
                .iter()
                .map(|space| inner.view.referenced_files_not_held_in(*space))
                .collect::<Result<Vec<_>, _>>()
                .map(|lists| lists.into_iter().flatten().collect()),
        };
        let Ok(referenced) = referenced else {
            // Looked at again with the next pass.
            inner.loads.look = look;
            return;
        };
        for at in referenced {
            let key = (at.space, at.file);
            let known = inner.loads.wanted.contains_key(&key)
                || inner.loads.left_out.contains(&at.space)
                || inner.loads.added.damaged_author(key).is_some();
            if known {
                continue;
            }
            let object = crate::object::Object::read(inner, at.space, &at.collection, at.object);
            // A file above a browser's cache limit is skipped, and refused
            // by nothing (RFC 0022, "Large files in a browser").
            let limit = inner.loads.cache_limit.unwrap_or(u64::MAX);
            let file = object
                .ok()
                .flatten()
                .and_then(|object| object.get::<File>(&at.field).ok().flatten())
                .filter(|file| file.file_id() == at.file && file.size() <= limit);
            if let Some(file) = file {
                inner.loads.wanted.insert(
                    key,
                    Wanted {
                        file,
                        waiters: Vec::new(),
                    },
                );
            }
        }
    }

    /// The files to load whose wait ended, as many as may start beside
    /// those `running` within `at_once`: those a `keep` waits for first.
    pub(crate) fn due(&self, now: Instant, at_once: usize) -> Vec<(CoreSpaceId, File)> {
        let mut due: Vec<_> = self
            .wanted
            .iter()
            .filter(|(key, _)| !self.running.contains(key))
            .filter(|(key, _)| self.retry.get(key).is_none_or(|(at, _)| *at <= now))
            .collect();
        due.sort_by_key(|(_, wanted)| wanted.waiters.is_empty());
        due.into_iter()
            .take(at_once.saturating_sub(self.running.len()))
            .map(|((space, _), wanted)| (*space, wanted.file.clone()))
            .collect()
    }

    /// Whether only loads nothing waits for, under `FilePolicy::All`, wait
    /// for the file `key`.
    pub(crate) fn background(&self, key: Key) -> bool {
        self.wanted
            .get(&key)
            .is_none_or(|wanted| wanted.waiters.is_empty())
    }

    /// When the file `key` is tried again, which a test looks at.
    #[cfg(test)]
    pub(crate) fn next_try(&self, key: Key) -> Option<Instant> {
        self.retry.get(&key).map(|(at, _)| *at)
    }

    /// When the next file that waits is tried again.
    pub(crate) fn next_due(&self) -> Option<Instant> {
        self.retry
            .iter()
            .filter(|(key, _)| self.wanted.contains_key(key))
            .map(|(_, (at, _))| *at)
            .min()
    }
}

/// The state of `file` of `space` on this member.
pub(crate) fn state(inner: &Inner, space: CoreSpaceId, file: &File) -> FileState {
    let key = (space, file.file_id());
    let local = inner
        .files
        .as_ref()
        .and_then(|store| store.local(space, file.file_id()).ok());
    // A file that is whole here, with its row, is whole: the row is what
    // the store holds, and a file without one was being let go (pm,
    // 2026-12-29, NOC-853).
    let recorded = matches!(inner.view.stored_file(space, file.file_id()), Ok(Some(_)));
    if local == Some(Local::Here) && recorded {
        return FileState::Here;
    }
    if let Some(author) = inner.loads.added.damaged_author(key) {
        return FileState::Damaged {
            author: crate::MemberId(author),
        };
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

/// `Unavailable` while the relay cannot be reached: `save` of a file that
/// is not local downloads it now (RFC 0009, "Files").
fn connected(inner: &Inner) -> Result<(), Error> {
    match inner.sync.as_ref().map(|sync| sync.connection) {
        Some(crate::sync::Connection::Connected) => Ok(()),
        _ => Err(Error::new(
            ErrorCode::Unavailable,
            crate::texts::error::STORED_FILE_OFFLINE,
        )),
    }
}

fn not_written(error: std::io::Error) -> Error {
    Error::new(
        crate::stored_file::io_code(&error),
        crate::texts::error::stored_file_not_written(error),
    )
}

impl SpaceFiles<'_> {
    /// Loads the file if this device does not hold it, and resolves once
    /// it is local; the SDK never deletes it on its own then. While the
    /// relay does not hold the file, or its load fails on the way, it reads
    /// `Waiting`, and `keep` waits on; offline it waits for the
    /// connection. A file whose bytes do not open with its reference is
    /// `FileDamaged`, and reads `Damaged` in every handle of this process
    /// until the next `keep`; a new process forgets it. A database opened
    /// without a relay answers `Unavailable` for a file it does not hold.
    pub async fn keep(&self, file: &File) -> Result<(), Error> {
        let space = self.space.id().0;
        let prepared = crate::stored_file::prepare(
            self.space.inner(),
            crate::stored_file::names_of(space, file.file_id()),
        )
        .await?;
        let wait = {
            let mut inner = lock(self.space.inner());
            crate::stored_file::held_here_with_store(&mut inner, space, file)?;
            if state(&inner, space, file) == FileState::Here {
                return Ok(());
            }
            // Above a browser's cache limit, the file is opened with `save`.
            if let Some(limit) = inner.loads.cache_limit.filter(|limit| file.size() > *limit) {
                return Err(Error::new(
                    ErrorCode::NotCacheable,
                    crate::texts::error::stored_file_not_cacheable(limit, file.size()),
                ));
            }
            relay(&inner)?;
            let (sender, receiver) = oneshot::channel();
            let key = (space, file.file_id());
            inner.loads.added.damaged(|damaged| damaged.remove(&key));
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
        // The load prepares the file's handles itself.
        prepared.release();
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
        let prepared = crate::stored_file::prepare(
            self.space.inner(),
            crate::stored_file::names_of(space, file.file_id()),
        )
        .await?;
        let released = self.release_prepared(space, file);
        // The file goes from OPFS before the release answers.
        prepared.settle().await?;
        released
    }

    fn release_prepared(&self, space: CoreSpaceId, file: &File) -> Result<(), Error> {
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
                // Under `FilePolicy::All`, it is loaded again.
                inner.loads.look.spaces.insert(space);
                crate::sync::wake(&inner);
                inner.status.notify();
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Writes the file's bytes to `sink`, checked chunk by chunk, without
    /// keeping them: from the store when the file is local, otherwise
    /// downloaded from the relay, as an export that reads many files in
    /// turn needs; while the relay cannot be reached that is
    /// `Unavailable`. A chunk that does not open stops it with
    /// `FileDamaged`, and a download that breaks with `Unavailable`; either
    /// way `sink` may hold the chunks before.
    pub async fn save(&self, file: &File, mut sink: impl Write) -> Result<(), Error> {
        let space = self.space.id().0;
        let prepared = crate::stored_file::prepare(
            self.space.inner(),
            crate::stored_file::names_of(space, file.file_id()),
        )
        .await?;
        let local = {
            let mut inner = lock(self.space.inner());
            crate::stored_file::held_here_with_store(&mut inner, space, file)?;
            state(&inner, space, file) == FileState::Here
        };
        prepared.release();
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
            connected(&inner)?;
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
                crate::texts::error::STORED_FILE_DOWNLOAD_BROKE,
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

/// What a test sets for a push (NOC-1097): `stop_after_files` ends a push
/// once its stored files went up, before any change, as a connection
/// that ends there would; `stopped` counts the pushes it ended;
/// `fails_for` lets those files fail on their own; `rate_limited`
/// answers every upload request as a relay that asks to slow down; and
/// `asked` counts the upload requests.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct PushTest {
    pub(crate) stop_after_files: bool,
    pub(crate) stopped: u32,
    /// The files that fail on the way on their own, in the test's place.
    pub(crate) fails_for: BTreeSet<ncdb_core::sealed_file::FileId>,
    /// Whether the relay answers every upload request with `rate_limited`,
    /// in the test's place.
    pub(crate) rate_limited: bool,
    /// How many upload requests the session asked.
    pub(crate) asked: u32,
    /// How long an add above the cache limit goes on failing, in the
    /// two minutes' place (`stored_file::large`).
    pub(crate) large_add_failing: Option<std::time::Duration>,
    /// The lifetime the part URLs of every upload answer read as, and how
    /// long ago they read as issued, in the URLs' place (NOC-1106).
    pub(crate) aged_urls: Option<(std::time::Duration, std::time::Duration)>,
    /// The space of each wave of parts, in order (NOC-1110).
    pub(crate) waves: Vec<ncdb_core::ids::SpaceId>,
}
