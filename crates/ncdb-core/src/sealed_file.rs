//! The sealed file of a stored file (RFC 0003, "Sealed file"; RFC 0022,
//! "How a stored file is sealed" and "Format of a sealed file").

#![allow(unused_variables, clippy::missing_panics_doc)]

use std::fmt;

use zeroize::Zeroizing;

use crate::keys::FileKey;

/// The largest stored file, in bytes before padding: 1 GiB.
pub const LARGEST: u64 = 1_073_741_824;

/// The bytes of the padded file each chunk holds, the last one fewer.
pub const CHUNK: usize = 65_536;

/// The length of the header in front of the chunks.
pub const HEADER_LEN: usize = 25;

/// A file id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileId(pub [u8; 32]);

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

/// Where the chunks of a file of a given size lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {}

impl Layout {
    /// The layout of a file of `size` bytes.
    pub fn of(size: u64) -> Option<Layout> {
        todo!()
    }
    /// The padded size.
    pub fn padded(&self) -> u64 {
        todo!()
    }
    /// The number of chunks.
    pub fn chunks(&self) -> u64 {
        todo!()
    }
    /// The sealed size.
    pub fn sealed_size(&self) -> u64 {
        todo!()
    }
    /// The number of parts.
    pub fn parts(&self) -> u64 {
        todo!()
    }
    /// The plaintext length of chunk `index`.
    pub fn chunk_len(&self, index: u64) -> usize {
        todo!()
    }
    /// Whether chunk `index` is the last.
    pub fn is_last(&self, index: u64) -> bool {
        todo!()
    }
    /// Where chunk `index` starts in the sealed file.
    pub fn chunk_start(&self, index: u64) -> u64 {
        todo!()
    }
}

/// Why a sealed file does not open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damaged {
    /// Its length is not the sealed size of its size.
    Size,
    /// Its header is not this format's.
    Header,
    /// Its parts do not hash to its id.
    Id,
    /// This chunk does not open.
    Chunk(u64),
}

/// A file above [`LARGEST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLarge;

/// A sealed file and its id.
pub struct Sealed {
    /// The sealed bytes.
    pub bytes: Vec<u8>,
    /// The file id.
    pub id: FileId,
}

/// Hashes sealed bytes into parts and the file id.
pub struct IdHasher {}

impl IdHasher {
    /// A hasher with no bytes yet.
    pub fn new() -> IdHasher {
        todo!()
    }
    /// Hashes the next sealed bytes.
    pub fn update(&mut self, bytes: &[u8]) {
        todo!()
    }
    /// The file id and the parts' hashes.
    pub fn finish(self) -> (FileId, Vec<[u8; 32]>) {
        todo!()
    }
}

impl Default for IdHasher {
    fn default() -> IdHasher {
        IdHasher::new()
    }
}

/// Seals and opens chunks under a file key's subkey.
pub struct ChunkCipher {}

impl ChunkCipher {
    /// The cipher of `key`.
    pub fn new(key: &FileKey) -> ChunkCipher {
        todo!()
    }
    /// Opens chunk `index`.
    pub fn open(&self, index: u64, last: bool, chunk: &[u8]) -> Result<Zeroizing<Vec<u8>>, Damaged> {
        todo!()
    }
}

/// The Padmé length of a file of `size` bytes.
pub fn padme(size: u64) -> u64 {
    todo!()
}

/// The sealed size of the largest file.
pub fn largest_sealed_size() -> u64 {
    todo!()
}

/// The header.
pub fn header() -> [u8; HEADER_LEN] {
    todo!()
}

/// The file id of these part hashes.
pub fn file_id(parts: &[[u8; 32]]) -> FileId {
    todo!()
}

/// Seals `file` under `key`.
pub fn seal(key: &FileKey, file: &[u8]) -> Result<Sealed, TooLarge> {
    todo!()
}

/// Seals `file` under `key` with the given nonces.
pub fn seal_with_nonces(
    key: &FileKey,
    file: &[u8],
    nonce: impl FnMut(u64) -> [u8; 24],
) -> Result<Sealed, TooLarge> {
    todo!()
}

/// Opens `sealed`.
pub fn open(key: &FileKey, id: FileId, size: u64, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, Damaged> {
    todo!()
}
