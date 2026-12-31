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

use sha2::{Digest, Sha256};

use crate::file_sealer::{Length, Sealer};
use crate::keys::{self, FileKey};
use crate::seal::NONCE_LEN;
use crate::sealed_file::{FileId, Layout, PART, TooLarge};
use crate::texts;

/// The nonces of a file's chunks, one for each, shared by the passes.
type Nonces = Arc<[[u8; NONCE_LEN]]>;

/// A sealer that takes chunk i's nonce from `nonces`.
fn sealer(key: &FileKey, size: u64, nonces: &Nonces) -> Result<Sealer, TooLarge> {
    let nonces = Arc::clone(nonces);
    Sealer::with_nonces(key, size, move |index| {
        nonces[usize::try_from(index).expect("a chunk index of a file of at most 1 GiB")]
    })
}

/// What the first pass learned: the size, the id, each part's hash, and the
/// nonce of each chunk. Nothing in it is secret.
#[derive(Clone)]
pub struct Plan {
    size: u64,
    id: FileId,
    parts: Vec<[u8; 32]>,
    nonces: Nonces,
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

    /// The size of the sealed file, which the upload request names.
    pub fn sealed_size(&self) -> u64 {
        Layout::of(self.size)
            .expect("a plan's size is at most 1 GiB")
            .sealed_size()
    }

    /// The SHA-256 of each sealed part, in order, as the upload request
    /// names them.
    pub fn parts(&self) -> &[[u8; 32]] {
        &self.parts
    }
}

/// The first reading: seals a file of a known size to learn its [`Plan`].
pub struct FirstPass {
    sealer: Sealer,
    size: u64,
    nonces: Nonces,
}

impl FirstPass {
    /// A first pass over a file of `size` bytes under `key`, with a random
    /// nonce for each chunk; a size above 1 GiB is refused.
    ///
    /// # Panics
    ///
    /// When the platform has no secure random generator.
    pub fn new(key: &FileKey, size: u64) -> Result<FirstPass, TooLarge> {
        FirstPass::with_nonces(key, size, |_| *keys::random::<NONCE_LEN>())
    }

    /// [`FirstPass::new`] with the nonce of chunk i from `nonce(i)`, for test
    /// vectors. A nonce must never be used twice under one key.
    pub fn with_nonces(
        key: &FileKey,
        size: u64,
        nonce: impl FnMut(u64) -> [u8; NONCE_LEN],
    ) -> Result<FirstPass, TooLarge> {
        let layout = Layout::of(size).ok_or(TooLarge)?;
        let nonces: Nonces = (0..layout.chunks()).map(nonce).collect();
        Ok(FirstPass {
            sealer: sealer(key, size, &nonces)?,
            size,
            nonces,
        })
    }

    /// Takes the next bytes of the file; more bytes than the size are
    /// refused.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Length> {
        // The sealed bytes are only hashed: the sealer hashes them itself.
        self.sealer.push(bytes).map(drop)
    }

    /// The plan, once every byte of the file has arrived; fewer bytes than
    /// the size are refused.
    pub fn finish(self) -> Result<Plan, Length> {
        let finished = self.sealer.finish_parts()?;
        Ok(Plan {
            size: self.size,
            id: finished.id,
            parts: finished.parts,
            nonces: self.nonces,
        })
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
    sealer: Sealer,
    check: Check,
}

/// What a second pass checks its sealed bytes against, and how far it got.
struct Check {
    /// The hash of each part, from the first pass.
    parts: Vec<[u8; 32]>,
    /// Sealed bytes of the next part, not checked yet.
    held: Vec<u8>,
    /// The index of the next part.
    next: u64,
    /// Why the pass ended, once it has.
    ended: Option<Reseal>,
}

impl SecondPass {
    /// A second pass over the file `plan` was made from, under the same
    /// `key`.
    pub fn new(key: &FileKey, plan: &Plan) -> SecondPass {
        SecondPass {
            sealer: sealer(key, plan.size, &plan.nonces)
                .expect("a plan's size is at most 1 GiB, as its first pass checked"),
            check: Check {
                parts: plan.parts.clone(),
                held: Vec::new(),
                next: 0,
                ended: None,
            },
        }
    }

    /// Takes the next bytes of the file and gives the parts they complete,
    /// each checked. A part that doesn't match ends the pass: it is dropped
    /// with every part this call completed, and this call and every later
    /// one fail.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Part>, Reseal> {
        if let Some(end) = self.check.ended {
            return Err(end);
        }
        match self.sealer.push(bytes) {
            Ok(sealed) => self.check.held.extend_from_slice(&sealed),
            Err(Length) => return Err(self.check.end(Reseal::Length)),
        }
        self.check.whole_parts(false)
    }

    /// The last parts, checked, once every byte of the file has arrived.
    pub fn finish(self) -> Result<Vec<Part>, Reseal> {
        let SecondPass { sealer, mut check } = self;
        if let Some(end) = check.ended {
            return Err(end);
        }
        let finished = sealer.finish_parts()?;
        check.held.extend_from_slice(&finished.tail);
        let parts = check.whole_parts(true)?;
        // The same size gives the same number of parts, so this holds; a
        // pass short of them would hand out nothing more.
        match check.next == check.parts.len() as u64 {
            true => Ok(parts),
            false => Err(Reseal::Changed { part: check.next }),
        }
    }
}

impl Check {
    /// Checks and hands out each whole part held, and the part left at the
    /// end when `last`.
    fn whole_parts(&mut self, last: bool) -> Result<Vec<Part>, Reseal> {
        let mut parts = Vec::new();
        while self.held.len() >= PART || (last && !self.held.is_empty()) {
            let rest = self.held.split_off(self.held.len().min(PART));
            let bytes = std::mem::replace(&mut self.held, rest);
            let index = self.next;
            let expected = usize::try_from(index)
                .ok()
                .and_then(|index| self.parts.get(index));
            if expected != Some(&Sha256::digest(&bytes).into()) {
                drop(bytes);
                return Err(self.end(Reseal::Changed { part: index }));
            }
            parts.push(Part { index, bytes });
            self.next += 1;
        }
        Ok(parts)
    }

    /// Ends the pass: drops what it holds and fails every later call.
    fn end(&mut self, end: Reseal) -> Reseal {
        self.held = Vec::new();
        self.ended = Some(end);
        end
    }
}
