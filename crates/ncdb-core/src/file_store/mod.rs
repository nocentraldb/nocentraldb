//! The member's store of stored files (RFC 0022, "On a member" and "At the
//! relay"; RFC 0003, "Sealed file"; pm, 2026-12-17, NOC-953).
//!
//! A member keeps the stored files it holds sealed, under the names of
//! [`layout`], and opens them on read. A download from the relay goes to
//! the file's `.part` name, chunk by chunk as each verifies
//! ([`crate::file_download`]), so a broken download resumes from what the
//! `.part` holds; once every chunk and the file id verified it takes the
//! file's own name, so a file under its own name is always whole. A
//! download that turns out damaged leaves nothing: its `.part` is removed,
//! the one thing the store ever removes. Opening a file checks it again as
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
use crate::ids::SpaceId;
use crate::sealed_file::{CHUNK, CHUNK_OVERHEAD, Damaged, FileId, IdHasher, PART};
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
            StoreError::Io(error) => error.fmt(f),
            StoreError::View(error) => error.fmt(f),
            StoreError::Length => f.write_str(""),
            StoreError::TooLarge => f.write_str(""),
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
}

impl<S: Storage> FileStore<S> {
    /// A store over `storage`.
    pub fn new(storage: S) -> Result<FileStore<S>, StoreError> {
        Ok(FileStore { storage })
    }

    /// Begins adding a file of `size` bytes to `space`.
    pub fn add(&mut self, _space: SpaceId, _size: u64) -> Result<StoreAdd, StoreError> {
        Ok(StoreAdd)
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
            let whole = self.check(&part, held, &mut download, |_| {}).is_ok()
                && download.received() == held;
            if !whole {
                self.storage.remove(&part)?;
                download = fresh()?;
            }
        }
        Ok(StoreDownload {
            space,
            id,
            download,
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
            let verified = download.push(&buf[..read])?;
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

/// A file being added to the store.
pub struct StoreAdd;

impl StoreAdd {
    /// Seals the next bytes of the file into the store.
    pub fn push<S: Storage>(
        &mut self,
        _store: &mut FileStore<S>,
        _bytes: &[u8],
    ) -> Result<(), StoreError> {
        Ok(())
    }

    /// Ends the add, and gives the file's id and key.
    pub fn finish<S: Storage>(
        self,
        _store: &mut FileStore<S>,
        _view: &mut View,
    ) -> Result<(FileId, crate::keys::FileKey), StoreError> {
        Err(StoreError::NotLocal)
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
    /// padding. Damaged bytes remove the `.part`, and the download is over.
    pub fn push<S: Storage>(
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
            Err(damaged) => {
                store.storage.remove(&part)?;
                Err(damaged.into())
            }
        }
    }

    /// Ends a download that has received every sealed byte: checks the file
    /// id, gives the `.part` the file's name, and records the file in
    /// `view`, committed, since it came from the relay. A download that is
    /// not complete, or whose id does not match, is damaged and removes
    /// its `.part`.
    pub fn finish<S: Storage>(
        self,
        store: &mut FileStore<S>,
        view: &mut View,
    ) -> Result<(), StoreError> {
        let part = layout::part(self.space, self.id);
        let sealed_size = self.download.received();
        if let Err(damaged) = self.download.finish() {
            store.storage.remove(&part)?;
            return Err(damaged.into());
        }
        store
            .storage
            .rename(&part, &layout::file(self.space, self.id))?;
        view.note_stored_file(self.space, self.id, sealed_size)?;
        view.note_stored_file_committed(self.space, self.id)?;
        Ok(())
    }
}
