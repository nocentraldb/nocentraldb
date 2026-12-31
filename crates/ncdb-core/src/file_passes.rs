//! Sealing a stored file twice, so that it goes up without a sealed copy on
//! the device (RFC 0022, "Large files in a browser"; RFC 0009, "The cache
//! limit in a browser"; NOC-1084).
//!
//! A browser keeps no stored file above its cache limit, yet the upload
//! request names the file id and every part's hash before the first part
//! goes up, and the id is a hash over those hashes. So the file is read
//! twice:
//!
//! 1. [`FirstPass`] seals it to learn the id and the part hashes, and keeps
//!    only each chunk's nonce, 24 bytes for every 64 KiB. Its sealed bytes
//!    are dropped and never leave the device.
//! 2. [`SecondPass`] seals it again under the same key with the same nonces,
//!    and hands out each part once it is whole and its hash is the one the
//!    first pass gave.
//!
//! Sealing other bytes under the same key and nonce must never leave the
//! device. A file changed between the two readings seals to another part,
//! so the second pass holds each part until it is whole and checked: no
//! byte of a part is handed out before its hash matches, and a part that
//! doesn't match is dropped and ends the pass. Every byte that leaves is
//! therefore a byte the first pass sealed, however often a second pass over
//! the same [`Plan`] runs, as a resumed upload does.

use std::fmt;
use std::sync::Arc;

use crate::file_sealer::{Length, Sealer};
use crate::keys::FileKey;
use crate::seal::NONCE_LEN;
use crate::sealed_file::{FileId, TooLarge};
use crate::texts;

/// What the first pass learned: the size, the id, each part's hash, and the
/// nonce of each chunk. Nothing in it is secret.
#[derive(Clone)]
pub struct Plan {
    size: u64,
    id: FileId,
    parts: Vec<[u8; 32]>,
    nonces: Arc<[[u8; NONCE_LEN]]>,
}

impl fmt::Debug for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Plan")
            .field("size", &self.size)
            .field("id", &self.id)
            .field("parts", &self.parts.len())
            .finish_non_exhaustive()
    }
}

impl Plan {
    /// The size of the file, before padding.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The file id.
    pub fn id(&self) -> FileId {
        self.id
    }

    /// The SHA-256 of each sealed part, in order, as the upload request
    /// names them.
    pub fn parts(&self) -> &[[u8; 32]] {
        &self.parts
    }
}

/// The first reading: seals a file of a known size to learn its [`Plan`].
pub struct FirstPass {
    _sealer: Sealer,
}

impl FirstPass {
    /// A first pass over a file of `size` bytes under `key`, with a random
    /// nonce for each chunk; a size above 1 GiB is refused.
    ///
    /// # Panics
    ///
    /// When the platform has no secure random generator.
    pub fn new(_key: &FileKey, _size: u64) -> Result<FirstPass, TooLarge> {
        todo!()
    }

    /// [`FirstPass::new`] with the nonce of chunk i from `nonce(i)`, for test
    /// vectors. A nonce must never be used twice under one key.
    pub fn with_nonces(
        _key: &FileKey,
        _size: u64,
        _nonce: impl FnMut(u64) -> [u8; NONCE_LEN],
    ) -> Result<FirstPass, TooLarge> {
        todo!()
    }

    /// Takes the next bytes of the file; more bytes than the size are
    /// refused.
    pub fn push(&mut self, _bytes: &[u8]) -> Result<(), Length> {
        todo!()
    }

    /// The plan, once every byte of the file has arrived; fewer bytes than
    /// the size are refused.
    pub fn finish(self) -> Result<Plan, Length> {
        todo!()
    }
}

/// One sealed part, checked against the plan, ready to go up.
#[derive(Clone, PartialEq, Eq)]
pub struct Part {
    /// The part's index, from 0.
    pub index: u64,
    /// The part's sealed bytes: 8 MiB, the last one fewer.
    pub bytes: Vec<u8>,
}

impl fmt::Debug for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Part")
            .field("index", &self.index)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// Why a second pass ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reseal {
    /// More bytes than the plan's size, or fewer at the end.
    Length,
    /// The part at this index sealed to other bytes than in the first pass:
    /// the file changed between the readings. Nothing of that part was
    /// handed out.
    Changed {
        /// The part's index, from 0.
        part: u64,
    },
}

impl fmt::Display for Reseal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reseal::Length => Length.fmt(f),
            Reseal::Changed { part } => f.write_str(&texts::file_changed_between_passes(part)),
        }
    }
}

impl std::error::Error for Reseal {}

impl From<Length> for Reseal {
    fn from(_: Length) -> Reseal {
        Reseal::Length
    }
}

/// The second reading: seals the file again with the plan's nonces and hands
/// out each part once it is whole and checked.
pub struct SecondPass {
    _sealer: Sealer,
}

impl SecondPass {
    /// A second pass over the file `plan` was made from, under the same
    /// `key`.
    pub fn new(_key: &FileKey, _plan: &Plan) -> SecondPass {
        todo!()
    }

    /// Takes the next bytes of the file and gives the parts they complete,
    /// each checked. A part that doesn't match ends the pass: it is dropped,
    /// and this call and every later one fail.
    pub fn push(&mut self, _bytes: &[u8]) -> Result<Vec<Part>, Reseal> {
        todo!()
    }

    /// The last parts, checked, once every byte of the file has arrived.
    pub fn finish(self) -> Result<Vec<Part>, Reseal> {
        todo!()
    }
}
