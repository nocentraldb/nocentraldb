//! The member's store of stored files (RFC 0022, "On a member").

pub mod layout;
mod storage;

use std::io;

use zeroize::Zeroizing;

use crate::file_download::Download;
use crate::file_reference::FileReference;
use crate::ids::SpaceId;
use crate::sealed_file::{Damaged, FileId};
use crate::view::{self, View};

#[cfg(not(target_arch = "wasm32"))]
pub use storage::DirectoryStorage;
pub use storage::{MemoryStorage, Storage};

/// What this device holds of a stored file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Local {
    /// The store holds it whole.
    Here,
    /// A download holds this many verified sealed bytes of it.
    Partial(u64),
    /// The store holds nothing of it.
    Absent,
}

/// Why the store could not do what it was asked.
#[derive(Debug)]
pub enum StoreError {
    /// The file's bytes do not check.
    Damaged(Damaged),
    /// The store does not hold the file.
    NotLocal,
    /// Reading or writing the storage failed.
    Io(io::Error),
    /// The view failed.
    View(view::Error),
}

/// The stored files of one member.
pub struct FileStore<S> {
    storage: S,
}

/// A download into the store.
pub struct StoreDownload {
    _download: Option<Download>,
}

impl<S: Storage> FileStore<S> {
    /// A store over `storage`.
    pub fn new(storage: S) -> FileStore<S> {
        FileStore { storage }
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
    /// What this device holds of the file.
    pub fn local(&self, _space: SpaceId, _id: FileId) -> Result<Local, StoreError> {
        Ok(Local::Here)
    }
    /// Begins or resumes a download.
    pub fn download(
        &mut self,
        _space: SpaceId,
        _reference: &FileReference,
    ) -> Result<StoreDownload, StoreError> {
        Ok(StoreDownload { _download: None })
    }
    /// Opens the file chunk by chunk.
    pub fn open(
        &self,
        _view: &mut View,
        _space: SpaceId,
        _reference: &FileReference,
        _at: u64,
        _sink: impl FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        Ok(())
    }
    /// The SHA-256 of each part.
    pub fn part_hashes(&self, _space: SpaceId, _id: FileId) -> Result<Vec<[u8; 32]>, StoreError> {
        Ok(Vec::new())
    }
    /// Part `index` of the sealed file.
    pub fn read_part(
        &self,
        _space: SpaceId,
        _id: FileId,
        _index: u64,
    ) -> Result<Vec<u8>, StoreError> {
        Ok(Vec::new())
    }
}

impl StoreDownload {
    /// Where the download resumes.
    pub fn resume_from(&self) -> u64 {
        1
    }
    /// Checks and keeps the next bytes.
    pub fn push<S: Storage>(
        &mut self,
        _store: &mut FileStore<S>,
        _bytes: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        Ok(Zeroizing::new(Vec::new()))
    }
    /// Finishes the download.
    pub fn finish<S: Storage>(
        self,
        _store: &mut FileStore<S>,
        _view: &mut View,
    ) -> Result<(), StoreError> {
        Ok(())
    }
}
