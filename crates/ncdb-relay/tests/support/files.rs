//! A sealed file as the relay sees it: bytes it cannot read, cut into 8
//! MiB parts, each with its SHA-256 hash, and the file id over them (RFC
//! 0022, "Format of a sealed file"). The relay never opens a file, so the
//! bytes here are any bytes.

use ncdb_core::sealed_file::{self, FileId, PART};
use sha2::{Digest, Sha256};

/// A sealed file of `size` bytes, each byte `fill`.
pub struct Sealed {
    pub bytes: Vec<u8>,
    pub id: FileId,
    pub hashes: Vec<[u8; 32]>,
}

impl Sealed {
    pub fn new(size: usize, fill: u8) -> Sealed {
        let bytes: Vec<u8> = (0..size).map(|i| fill ^ (i % 251) as u8).collect();
        let hashes: Vec<[u8; 32]> = bytes
            .chunks(PART)
            .map(|part| Sha256::digest(part).into())
            .collect();
        Sealed {
            id: sealed_file::file_id(&hashes),
            bytes,
            hashes,
        }
    }

    pub fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    /// Part `n`'s bytes.
    pub fn part(&self, n: u64) -> Vec<u8> {
        self.bytes.chunks(PART).nth(n as usize).unwrap().to_vec()
    }
}
