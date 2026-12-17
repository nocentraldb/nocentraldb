//! Sealing a stored file as it is read.

use std::fmt;

use crate::keys::FileKey;
use crate::sealed_file::{FileId, TooLarge};

/// Seals one stored file from its bytes as they come.
pub struct Sealer;

/// More or fewer bytes than the size the sealer was given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Length;

impl fmt::Display for Length {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("")
    }
}

impl std::error::Error for Length {}

impl Sealer {
    /// A sealer of a file of `size` bytes.
    pub fn new(_key: &FileKey, _size: u64) -> Result<Sealer, TooLarge> {
        Ok(Sealer)
    }

    /// [`Sealer::new`] with the nonce of chunk i from `nonce(i)`.
    pub fn with_nonces(
        _key: &FileKey,
        _size: u64,
        _nonce: impl FnMut(u64) -> [u8; 24] + Send + 'static,
    ) -> Result<Sealer, TooLarge> {
        Ok(Sealer)
    }

    /// Seals the next bytes of the file.
    pub fn push(&mut self, _bytes: &[u8]) -> Result<Vec<u8>, Length> {
        Ok(Vec::new())
    }

    /// The last sealed bytes and the file id.
    pub fn finish(self) -> Result<(Vec<u8>, FileId), Length> {
        Ok((Vec::new(), FileId([0; 32])))
    }
}
