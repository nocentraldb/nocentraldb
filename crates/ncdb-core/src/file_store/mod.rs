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

use std::fmt;
use std::io;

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
}

/// A download of one stored file into the store, begun or resumed by
/// [`FileStore::download`].
pub struct StoreDownload {
    space: SpaceId,
    id: FileId,
    download: Download,
    failed: Option<Damaged>,
}

impl<S: Storage> FileStore<S> {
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
        Ok(FileStore { storage })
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
    /// `.part` that does not check, or ends inside a chunk, is removed and
    /// the download begins anew. The SDK then asks the relay for the
    /// sealed bytes from [`StoreDownload::resume_from`] on.
    pub fn download(
        &mut self,
        space: SpaceId,
        reference: &FileReference,
    ) -> Result<StoreDownload, StoreError> {
        let id = reference.id;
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
        Ok(StoreDownload {
            space,
            id,
            download,
            failed: None,
        })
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
}

impl StoreAdd {
    /// Seals the next bytes of the file and appends them to the file
    /// being added. More bytes than its size remove it, and the add is over.
    pub fn push<S: Storage>(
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

    /// Ends the add once every byte of the file arrived: records the sealed
    /// file in `view`, not yet committed, then gives it its own name, so the
    /// store never holds a file under its name without its row, and gives
    /// its id and key, which the reference carries. Fewer bytes than its
    /// size remove it.
    pub fn finish<S: Storage>(
        self,
        store: &mut FileStore<S>,
        view: &mut View,
    ) -> Result<(FileId, FileKey), StoreError> {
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
        view.note_stored_file(self.space, id, self.sealed_size)?;
        store
            .storage
            .rename(&self.name, &layout::file(self.space, id))?;
        Ok((id, self.key))
    }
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
    /// or header removes its `.part`. After an error the download is over,
    /// and every later push and its finish give that error.
    pub fn push<S: Storage>(
        &mut self,
        store: &mut FileStore<S>,
        bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        if let Some(failed) = self.failed {
            return Err(failed.into());
        }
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
                self.failed = Some(damaged);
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
    /// holds a file under its name without its row. A download whose id
    /// does not match is damaged and removes its `.part`. One finished
    /// before every byte arrived is [`StoreError::Incomplete`] and keeps
    /// its `.part`.
    pub fn finish<S: Storage>(
        self,
        store: &mut FileStore<S>,
        view: &mut View,
    ) -> Result<(), StoreError> {
        if let Some(failed) = self.failed {
            return Err(failed.into());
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
        view.note_stored_file(self.space, self.id, sealed_size)?;
        view.note_stored_file_committed(self.space, self.id)?;
        store
            .storage
            .rename(&part, &layout::file(self.space, self.id))?;
        Ok(())
    }
}
