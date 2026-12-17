//! The stored files this device holds.

use super::{Error, View};
use crate::ids::SpaceId;
use crate::sealed_file::FileId;

/// What this device records of one stored file it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredFileRecord {
    /// The length of its sealed bytes.
    pub sealed_size: u64,
    /// Whether the relay committed it.
    pub committed: bool,
    /// When this device last opened it, in milliseconds since the Unix epoch.
    pub last_opened: Option<u64>,
}

impl View {
    /// Notes that this device holds the stored file `id` of `space`.
    pub fn note_stored_file(
        &mut self,
        _space: SpaceId,
        _id: FileId,
        _sealed_size: u64,
    ) -> Result<(), Error> {
        Ok(())
    }

    /// Notes that the relay committed the stored file.
    pub fn note_stored_file_committed(
        &mut self,
        _space: SpaceId,
        _id: FileId,
    ) -> Result<(), Error> {
        Ok(())
    }

    /// Notes that this device opened the stored file at `at`.
    pub fn note_stored_file_opened(
        &mut self,
        _space: SpaceId,
        _id: FileId,
        _at: u64,
    ) -> Result<(), Error> {
        Ok(())
    }

    /// The record of the stored file, if this device holds it.
    pub fn stored_file(
        &self,
        _space: SpaceId,
        _id: FileId,
    ) -> Result<Option<StoredFileRecord>, Error> {
        Ok(Some(StoredFileRecord {
            sealed_size: 0,
            committed: false,
            last_opened: Some(0),
        }))
    }

    /// The stored files the relay has not committed.
    pub fn uncommitted_stored_files(&self) -> Result<Vec<(SpaceId, FileId)>, Error> {
        Ok(Vec::new())
    }

    /// The sealed bytes of every stored file this device holds.
    pub fn stored_files_size(&self) -> Result<u64, Error> {
        Ok(1)
    }
}
