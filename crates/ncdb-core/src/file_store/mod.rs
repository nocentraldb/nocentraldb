//! The member's store of stored files (RFC 0022, "On a member" and "At the
//! relay"; RFC 0003, "Sealed file"; pm, 2026-12-17, NOC-953).
//!
//! A member keeps the stored files it holds sealed, under the names of
//! [`layout`], and opens them on read. A download from the relay goes to
//! the file's `.part` name, chunk by chunk as each verifies
//! ([`crate::file_download`]), so a broken download resumes from what the
//! `.part` holds; once every chunk and the file id verified it takes the
//! file's own name, so a file under its own name is always whole. A
//! download that turns out damaged leaves nothing: its `.part` is removed.
//! A file being added is sealed as its bytes arrive ([`crate::file_sealer`])
//! under a name of its own, and takes the file's name once its id is known;
//! a store removes an add a crash left behind when it is opened again, and
//! an add that got the wrong number of bytes at once. Nothing else is ever
//! removed: deleting a stored file, and releasing a local copy, come later
//! (RFC 0022, "Follow-up tickets", steps 5 and 6). Opening a file checks it again as
//! it reads it, chunk by chunk. An upload reads its parts of 8 MiB from the
//! store. The table `stored_files` records what the store holds
//! (`crate::view`).
//!
//! The network stays with the SDK: the store reads and writes only its
//! storage and the view.

pub mod layout;
mod storage;

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};

use zeroize::Zeroizing;

use crate::file_download::Download;
use crate::file_reference::FileReference;
use crate::file_sealer::{Length, Sealer};
use crate::ids::SpaceId;
use crate::keys::{self, FileKey};
use crate::sealed_file::{
    CHUNK, CHUNK_OVERHEAD, Damaged, FileId, IdHasher, Layout, PART, TooLarge,
};
use crate::texts;
use crate::view::{self, View};

#[cfg(not(target_arch = "wasm32"))]
pub use storage::DirectoryStorage;
pub use storage::{MemoryStorage, Storage};

/// How many bytes the store reads at a time: a whole number of sealed
/// chunks, about 1 MiB.
const READ: usize = 16 * (CHUNK + CHUNK_OVERHEAD);

/// What this device holds of a stored file: local information, never part
/// of the shared state (RFC 0022, "What a member sees before the bytes
/// arrive").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Local {
    /// The store holds it whole.
    Here,
    /// A download holds this many sealed bytes of it.
    Partial(u64),
    /// The store holds nothing of it.
    Absent,
}

/// Why the store could not do what it was asked. None carries a key or a
/// byte of a file.
#[derive(Debug)]
pub enum StoreError {
    /// The file's sealed bytes do not check: the member reports it as
    /// `damaged`.
    Damaged(Damaged),
    /// The store does not hold the file whole.
    NotLocal,
    /// A download was finished before every sealed byte arrived; its
    /// `.part` stays, and a new download resumes from it.
    Incomplete,
    /// The add or download met an error before and is over; a new add, or
    /// a new download from [`StoreDownload::resume_from`], starts again.
    Over,
    /// The store holds the file whole already; nothing was touched.
    Here,
    /// A download of the file is already running.
    Running,
    /// Reading or writing the storage failed.
    Io(io::Error),
    /// Recording the file in the view failed.
    View(view::Error),
    /// A file being added got more or fewer bytes than its size.
    Length,
    /// A file to add is above 1 GiB.
    TooLarge,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Damaged(damaged) => damaged.fmt(f),
            StoreError::NotLocal => f.write_str(texts::FILE_NOT_LOCAL),
            StoreError::Incomplete => f.write_str(texts::FILE_DOWNLOAD_INCOMPLETE),
            StoreError::Over => f.write_str(texts::FILE_WORK_OVER),
            StoreError::Here => f.write_str(texts::FILE_HERE),
            StoreError::Running => f.write_str(texts::FILE_RUNNING),
            StoreError::Io(error) => error.fmt(f),
            StoreError::View(error) => error.fmt(f),
            StoreError::Length => f.write_str(texts::FILE_ADD_LENGTH),
            StoreError::TooLarge => TooLarge.fmt(f),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> StoreError {
        StoreError::Io(error)
    }
}

impl From<view::Error> for StoreError {
    fn from(error: view::Error) -> StoreError {
        StoreError::View(error)
    }
}

impl From<Damaged> for StoreError {
    fn from(damaged: Damaged) -> StoreError {
        StoreError::Damaged(damaged)
    }
}

/// The stored files of one member, in `S`.
pub struct FileStore<S> {
    storage: S,
    /// The files a download is running for.
    running: Running,
}

/// The files a download is running for, shared with each download so that
/// it leaves the set when it is dropped.
type Running = Arc<Mutex<RunningSet>>;

/// Each running download's file, with the token of the download that holds
/// it, so that a download frees only its own place.
#[derive(Default)]
struct RunningSet {
    next: u64,
    files: BTreeMap<(SpaceId, FileId), u64>,
}

/// A download of one stored file into the store, begun or resumed by
/// [`FileStore::download`].
pub struct StoreDownload {
    space: SpaceId,
    id: FileId,
    download: Download,
    over: bool,
    running: RunningGuard,
}

/// Takes a download's file out of the running set when the download ends,
/// once, and only while the entry is its own.
struct RunningGuard {
    running: Running,
    file: (SpaceId, FileId),
    token: u64,
    released: bool,
}

impl RunningGuard {
    /// Takes the file out of the running set: the download is over. A guard
    /// that released before, or whose entry another download holds now,
    /// does nothing.
    fn release(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        if let Ok(mut running) = self.running.lock()
            && running.files.get(&self.file) == Some(&self.token)
        {
            running.files.remove(&self.file);
        }
    }
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// The downloads running in the stores of one database, which every
/// store of it shares, so that one download of a file runs at a time
/// whichever handle of the database asks (NOC-853).
#[derive(Clone, Default)]
pub struct Downloads(Running);

impl<S: Storage> FileStore<S> {
    /// A store over `storage` for another handle of a database whose store
    /// is open already: it cleans nothing, since that handle may be adding
    /// a file, and shares that store's `downloads`.
    pub fn join(storage: S, downloads: Downloads) -> FileStore<S> {
        FileStore {
            storage,
            running: downloads.0,
        }
    }

    /// The downloads this store shares with the stores that join it.
    pub fn downloads(&self) -> Downloads {
        Downloads(self.running.clone())
    }

    /// A store over `storage`. It removes every file being added that a
    /// crash or a killed app left behind: no write can name one.
    pub fn new(mut storage: S, view: &mut View) -> Result<FileStore<S>, StoreError> {
        for name in storage.list()? {
            if layout::is_adding(&name) {
                storage.remove(&name)?;
            }
        }
        for (space, id, sealed_size) in view.stored_file_records()? {
            if storage.size(&layout::file(space, id))? != Some(sealed_size) {
                view.forget_stored_file(space, id)?;
            }
        }
        Ok(FileStore {
            storage,
            running: Running::default(),
        })
    }

    /// Begins adding a file of `size` bytes to `space`: draws its file key
    /// and seals it, as [`StoreAdd::push`] gets its bytes, under a name of
    /// its own until its id is known. A file above 1 GiB is refused before
    /// anything is stored.
    ///
    /// # Panics
    ///
    /// When the platform has no secure random generator.
    pub fn add(&mut self, space: SpaceId, size: u64) -> Result<StoreAdd, StoreError> {
        let key = FileKey::generate();
        let sealer = Sealer::new(&key, size).map_err(|TooLarge| StoreError::TooLarge)?;
        Ok(StoreAdd {
            space,
            name: layout::adding(space, *keys::random::<16>()),
            sealer,
            key,
            sealed_size: Layout::of(size).map_or(0, |layout| layout.sealed_size()),
            over: false,
        })
    }

    /// Its storage.
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// Its storage, to change.
    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    /// Its storage, given back.
    pub fn into_storage(self) -> S {
        self.storage
    }

    /// What this device holds of the file `id` of `space`.
    pub fn local(&self, space: SpaceId, id: FileId) -> Result<Local, StoreError> {
        if self.storage.size(&layout::file(space, id))?.is_some() {
            return Ok(Local::Here);
        }
        Ok(match self.storage.size(&layout::part(space, id))? {
            Some(held) => Local::Partial(held),
            None => Local::Absent,
        })
    }

    /// Begins the download of the file `reference` names, or resumes it
    /// from what its `.part` holds: those bytes are checked again, and a
    /// `.part` that does not check, or ends inside a chunk, is cut back to
    /// the end of the last chunk that verified, and the download resumes
    /// from there; a `.part` with no chunk that verifies, not even its
    /// header, is removed and the download begins anew. The SDK then asks
    /// the relay for the sealed bytes from [`StoreDownload::resume_from`] on.
    pub fn download(
        &mut self,
        space: SpaceId,
        reference: &FileReference,
    ) -> Result<StoreDownload, StoreError> {
        let id = reference.id;
        if self.local(space, id)? == Local::Here {
            return Err(StoreError::Here);
        }
        if self.is_running(space, id) {
            return Err(StoreError::Running);
        }
        let fresh = || Download::new(&reference.key, id, reference.size);
        let part = layout::part(space, id);
        let mut download = fresh()?;
        if let Some(held) = self.storage.size(&part)? {
            let checked = self.check(&part, held, &mut download, |_| {}).is_ok();
            let verified = download.received();
            if !checked || verified != held {
                // Cut the `.part` back to the chunks that verified, and
                // resume after them.
                download = fresh()?;
                if verified == 0 {
                    self.storage.remove(&part)?;
                } else {
                    self.storage.truncate(&part, verified)?;
                    self.check(&part, verified, &mut download, |_| {})?;
                }
            }
        }
        let token = {
            let mut running = self.running.lock().map_err(|_| StoreError::Running)?;
            if running.files.contains_key(&(space, id)) {
                return Err(StoreError::Running);
            }
            running.next += 1;
            let token = running.next;
            running.files.insert((space, id), token);
            token
        };
        Ok(StoreDownload {
            space,
            id,
            download,
            over: false,
            running: RunningGuard {
                running: Arc::clone(&self.running),
                file: (space, id),
                token,
                released: false,
            },
        })
    }

    /// Whether a download of the file `id` of `space` is running; a store
    /// that cannot tell, its lock poisoned, answers that one is.
    fn is_running(&self, space: SpaceId, id: FileId) -> bool {
        self.running
            .lock()
            .map_or(true, |running| running.files.contains_key(&(space, id)))
    }

    /// Feeds the `len` bytes under `name` to `download`, giving `sink` the
    /// file bytes of each chunk that verifies.
    fn check(
        &self,
        name: &str,
        len: u64,
        download: &mut Download,
        mut sink: impl FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        let mut buf = vec![0; READ];
        let mut offset = 0;
        while offset < len {
            let read = self.storage.read(name, offset, &mut buf)?;
            if read == 0 {
                break;
            }
            let verified = match download.push(&buf[..read]) {
                Ok(verified) => verified,
                Err(stopped) => {
                    sink(&stopped.verified.file);
                    return Err(stopped.damaged.into());
                }
            };
            sink(&verified.file);
            offset += read as u64;
        }
        Ok(())
    }

    /// Opens the file `reference` names, checking it chunk by chunk as it
    /// reads it, and gives `sink` its bytes, without padding, as each chunk
    /// verifies. Once the whole file and its id verified, notes in `view`
    /// that this device opened it at `at`, in milliseconds since the Unix
    /// epoch. A file whose bytes do not check is damaged; the store keeps
    /// it, and `sink` may have had the bytes of the chunks before.
    pub fn open(
        &self,
        view: &mut View,
        space: SpaceId,
        reference: &FileReference,
        at: u64,
        sink: impl FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        let name = layout::file(space, reference.id);
        let len = self.storage.size(&name)?.ok_or(StoreError::NotLocal)?;
        let mut download = Download::new(&reference.key, reference.id, reference.size)?;
        self.check(&name, len, &mut download, sink)?;
        download.finish()?;
        view.note_stored_file_opened(space, reference.id, at)?;
        Ok(())
    }

    /// Removes the stored file `id` of `space` from the store, and then its
    /// row from `view`: a store that opens drops a row whose file is gone,
    /// so no failure between the two leaves a file without its row.
    pub fn remove(
        &mut self,
        view: &mut View,
        space: SpaceId,
        id: FileId,
    ) -> Result<(), StoreError> {
        self.storage.remove(&layout::file(space, id))?;
        view.forget_stored_file(space, id)?;
        Ok(())
    }

    /// Copies the stored file `id` of `from`, which the store holds
    /// whole, into the store of `to`, under a name of its own until the
    /// copy is whole, and records it committed in `view`: the relay copied
    /// it first (RFC 0022, "Moving and copying an object"; pm, 2026-12-22,
    /// NOC-954). The first stays. A file `to` holds whole already is left
    /// as it is; one `from` does not hold whole is [`StoreError::NotLocal`].
    pub fn copy(
        &mut self,
        view: &mut View,
        from: SpaceId,
        to: SpaceId,
        id: FileId,
    ) -> Result<(), StoreError> {
        if self.local(to, id)? == Local::Here {
            return Ok(());
        }
        if self.local(from, id)? != Local::Here {
            return Err(StoreError::NotLocal);
        }
        let source = layout::file(from, id);
        let size = self.storage.size(&source)?.ok_or(StoreError::NotLocal)?;
        let name = layout::adding(to, *keys::random::<16>());
        if let Err(error) = self.storage.copy(&source, &name) {
            self.storage.remove(&name)?;
            return Err(error.into());
        }
        name_after_row(self, view, to, id, size, Row::Downloaded, &name)
    }

    /// The SHA-256 of each part of 8 MiB of the sealed file, in order, as
    /// the relay's presigned URLs fix them (RFC 0022, "At the relay").
    pub fn part_hashes(&self, space: SpaceId, id: FileId) -> Result<Vec<[u8; 32]>, StoreError> {
        let name = layout::file(space, id);
        let len = self.storage.size(&name)?.ok_or(StoreError::NotLocal)?;
        let mut hasher = IdHasher::new();
        let mut buf = vec![0; READ];
        let mut offset = 0;
        while offset < len {
            let read = self.storage.read(&name, offset, &mut buf)?;
            if read == 0 {
                break;
            }
            hasher.update(&buf[..read]);
            offset += read as u64;
        }
        Ok(hasher.finish().1)
    }

    /// Part `index` of the sealed file: 8 MiB of its bytes, the last part
    /// fewer.
    pub fn read_part(&self, space: SpaceId, id: FileId, index: u64) -> Result<Vec<u8>, StoreError> {
        let name = layout::file(space, id);
        let len = self.storage.size(&name)?.ok_or(StoreError::NotLocal)?;
        let start = index.saturating_mul(PART as u64);
        if start >= len {
            return Err(StoreError::Io(io::Error::from(io::ErrorKind::InvalidInput)));
        }
        let mut part = vec![0; (len - start).min(PART as u64) as usize];
        let read = self.storage.read(&name, start, &mut part)?;
        part.truncate(read);
        Ok(part)
    }
}

/// A file being added to the store, begun by [`FileStore::add`]
/// (`space.files.add`).
pub struct StoreAdd {
    space: SpaceId,
    name: String,
    sealer: Sealer,
    key: FileKey,
    sealed_size: u64,
    over: bool,
}

impl StoreAdd {
    /// Seals the next bytes of the file and appends them to the file
    /// being added. More bytes than its size remove it. After any error the
    /// add is over: every later push and its finish give
    /// [`StoreError::Over`], and it never gives the file a name.
    pub fn push<S: Storage>(
        &mut self,
        store: &mut FileStore<S>,
        bytes: &[u8],
    ) -> Result<(), StoreError> {
        if self.over {
            return Err(StoreError::Over);
        }
        let pushed = self.seal(store, bytes);
        self.over = pushed.is_err();
        pushed
    }

    fn seal<S: Storage>(
        &mut self,
        store: &mut FileStore<S>,
        bytes: &[u8],
    ) -> Result<(), StoreError> {
        match self.sealer.push(bytes) {
            Ok(sealed) => {
                if !sealed.is_empty() {
                    store.storage.append(&self.name, &sealed)?;
                }
                Ok(())
            }
            Err(Length) => {
                store.storage.remove(&self.name)?;
                Err(StoreError::Length)
            }
        }
    }

    /// Gives the add up, as when the app's bytes fail: removes what it
    /// sealed so far.
    pub fn abort<S: Storage>(self, store: &mut FileStore<S>) -> Result<(), StoreError> {
        store.storage.remove(&self.name)?;
        Ok(())
    }

    /// Ends the add once every byte of the file arrived: records the sealed
    /// file in `view`, not yet committed, then gives it its own name, so the
    /// store never holds a file under its name without its row, and gives
    /// its id and key, which the reference carries. Fewer bytes than its
    /// size remove it. A rename that fails drops the row again, so the
    /// table holds a row only for a file the store holds whole.
    pub fn finish<S: Storage>(
        self,
        store: &mut FileStore<S>,
        view: &mut View,
    ) -> Result<(FileId, FileKey), StoreError> {
        if self.over {
            return Err(StoreError::Over);
        }
        let (tail, id) = match self.sealer.finish() {
            Ok(done) => done,
            Err(Length) => {
                store.storage.remove(&self.name)?;
                return Err(StoreError::Length);
            }
        };
        if !tail.is_empty() {
            store.storage.append(&self.name, &tail)?;
        }
        name_after_row(
            store,
            view,
            self.space,
            id,
            self.sealed_size,
            Row::Added,
            &self.name,
        )?;
        Ok((id, self.key))
    }
}

/// How a stored file came into the store, which its row records.
#[derive(Clone, Copy)]
enum Row {
    /// `space.files.add` sealed it on this device: not committed, and
    /// unset until a write sets it.
    Added,
    /// It came from the relay, which holds it committed.
    Downloaded,
}

/// Checks that `from` holds `sealed_size` bytes on storage, and removes it as
/// damaged otherwise; then records the stored file `id` of `space` in
/// `view`, committed when it came from the relay, in one statement, and
/// gives `from` the file's name. When
/// the rename fails it drops the row again before it returns the error, if
/// this call wrote it.
fn name_after_row<S: Storage>(
    store: &mut FileStore<S>,
    view: &mut View,
    space: SpaceId,
    id: FileId,
    sealed_size: u64,
    row: Row,
    from: &str,
) -> Result<(), StoreError> {
    if store.storage.size(from)? != Some(sealed_size) {
        store.storage.remove(from)?;
        return Err(Damaged::Size.into());
    }
    let inserted = match row {
        Row::Added => view.note_stored_file_added(space, id, sealed_size)?,
        Row::Downloaded => view.note_stored_file_as(space, id, sealed_size, true)?,
    };
    if let Err(error) = store.storage.rename(from, &layout::file(space, id)) {
        if inserted {
            view.forget_stored_file(space, id)?;
        }
        return Err(error.into());
    }
    Ok(())
}

impl StoreDownload {
    /// The offset of the sealed bytes the relay sends next: the start of
    /// the first chunk that has not verified.
    pub fn resume_from(&self) -> u64 {
        self.download.received()
    }

    /// Checks the next sealed bytes from the relay, appends the chunks that
    /// verified to the file's `.part`, and gives their file bytes, without
    /// padding. A chunk that fails keeps the chunks before it in the `.part`
    /// for a new download to resume after; a download damaged in its size
    /// or header removes its `.part`. After any error, of the bytes or of
    /// the storage, the download is over: every later push and its finish
    /// give [`StoreError::Over`], and it never gives the file a name.
    pub fn push<S: Storage>(
        &mut self,
        store: &mut FileStore<S>,
        bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        if self.over {
            return Err(StoreError::Over);
        }
        let pushed = self.keep(store, bytes);
        if pushed.is_err() {
            self.over = true;
            self.running.release();
        }
        pushed
    }

    fn keep<S: Storage>(
        &mut self,
        store: &mut FileStore<S>,
        bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let part = layout::part(self.space, self.id);
        match self.download.push(bytes) {
            Ok(verified) => {
                if !verified.sealed.is_empty() {
                    store.storage.append(&part, &verified.sealed)?;
                }
                Ok(verified.file)
            }
            Err(stopped) => {
                let damaged = stopped.damaged;
                match damaged {
                    Damaged::Chunk(_) if !stopped.verified.sealed.is_empty() => {
                        store.storage.append(&part, &stopped.verified.sealed)?;
                    }
                    Damaged::Chunk(_) => {}
                    _ => store.storage.remove(&part)?,
                }
                Err(damaged.into())
            }
        }
    }

    /// Ends a download that has received every sealed byte: checks the file
    /// id, records the file in `view`, committed, since it came from the
    /// relay, and then gives the `.part` the file's name, so the store never
    /// holds a file under its name without its row; a rename that fails
    /// drops the row again. A download whose id does not match is damaged
    /// and removes its `.part`. One finished before every byte arrived is
    /// [`StoreError::Incomplete`] and keeps its `.part`. A download that met
    /// an error before gives [`StoreError::Over`].
    pub fn finish<S: Storage>(
        self,
        store: &mut FileStore<S>,
        view: &mut View,
    ) -> Result<(), StoreError> {
        if self.over {
            return Err(StoreError::Over);
        }
        if !self.download.complete() {
            return Err(StoreError::Incomplete);
        }
        let part = layout::part(self.space, self.id);
        let sealed_size = self.download.received();
        if let Err(damaged) = self.download.finish() {
            store.storage.remove(&part)?;
            return Err(damaged.into());
        }
        name_after_row(
            store,
            view,
            self.space,
            self.id,
            sealed_size,
            Row::Downloaded,
            &part,
        )
    }
}
