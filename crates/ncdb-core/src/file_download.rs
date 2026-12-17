//! Loading a stored file: checking its sealed bytes as they arrive (RFC
//! 0022, "At the relay" and "On a member").

use zeroize::Zeroizing;

use crate::keys::FileKey;
use crate::sealed_file::{Damaged, FileId};

/// A download of one stored file, checked as it arrives.
pub struct Download;

/// What one push released.
pub struct Verified {
    /// The sealed bytes that verified, to append to the member's store.
    pub sealed: Vec<u8>,
    /// Their bytes of the file, without padding.
    pub file: Zeroizing<Vec<u8>>,
}

impl Download {
    /// A download of the file a reference names by `id` and `size`.
    pub fn new(_key: &FileKey, _id: FileId, _size: u64) -> Result<Download, Damaged> {
        Ok(Download)
    }

    /// Checks the next bytes of the sealed file.
    pub fn push(&mut self, _bytes: &[u8]) -> Result<Verified, Damaged> {
        Ok(Verified {
            sealed: Vec::new(),
            file: Zeroizing::new(Vec::new()),
        })
    }

    /// The sealed bytes that verified so far.
    pub fn received(&self) -> u64 {
        0
    }

    /// Whether every sealed byte has arrived and verified.
    pub fn complete(&self) -> bool {
        false
    }

    /// Checks the file id once the download is complete.
    pub fn finish(self) -> Result<(), Damaged> {
        Err(Damaged::Id)
    }
}
