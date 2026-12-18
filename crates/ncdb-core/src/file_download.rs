//! Loading a stored file: checking its sealed bytes as they arrive (RFC
//! 0022, "At the relay" and "On a member"; RFC 0003, "Sealed file").
//!
//! A member reads a download from the relay in whatever pieces the network
//! gives it. [`Download`] checks the header, then opens each chunk only
//! once it has arrived whole and its tag verifies, and releases the chunk's
//! sealed bytes, for the member's store, and its bytes of the file, for a
//! sink, together. It never releases a byte of a chunk that did not verify,
//! so a store that appends what it releases holds only verified chunks, and
//! a broken download resumes from [`Download::received`], the start of the
//! first chunk that did not verify. Once every chunk has arrived,
//! [`Download::finish`] compares the parts' hashes with the file id.
//!
//! The network stays with the SDK: this module reads no byte from anywhere
//! but its caller.

use std::fmt;

use zeroize::Zeroizing;

use crate::keys::FileKey;
use crate::redact;
use crate::sealed_file::{
    self, CHUNK_OVERHEAD, ChunkCipher, Damaged, FileId, HEADER_LEN, IdHasher, Layout,
};

/// A download of one stored file, checked as it arrives.
pub struct Download {
    cipher: ChunkCipher,
    id: FileId,
    size: u64,
    layout: Layout,
    hasher: IdHasher,
    /// Sealed bytes that verified and were released.
    received: u64,
    /// Bytes of the file released, so that the padding is cut off.
    released: u64,
    /// The next chunk to verify.
    next: u64,
    /// Bytes of the header or of the next chunk that have not arrived whole.
    pending: Vec<u8>,
    /// The error that ended the download, which every later call gives.
    failed: Option<Damaged>,
}

/// A push that met damage: the damage, and the chunks of the same push that
/// verified before it, which a store keeps so that a new download resumes
/// after them.
pub struct Stopped {
    /// Why the download stopped.
    pub damaged: Damaged,
    /// The chunks of this push that verified before the damage.
    pub verified: Verified,
}

impl fmt::Debug for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stopped")
            .field("damaged", &self.damaged)
            .field(
                "verified",
                &redact::Size(self.verified.sealed.len(), "bytes"),
            )
            .finish()
    }
}

/// What one push released: the chunks that arrived whole and verified.
pub struct Verified {
    /// The sealed bytes that verified, to append to the member's store.
    pub sealed: Vec<u8>,
    /// Their bytes of the file, without padding.
    pub file: Zeroizing<Vec<u8>>,
}

impl Download {
    /// A download of the file a reference names by `id` and `size`, its
    /// length before padding; a size above 1 GiB is [`Damaged::Size`].
    pub fn new(key: &FileKey, id: FileId, size: u64) -> Result<Download, Damaged> {
        let layout = Layout::of(size).ok_or(Damaged::Size)?;
        Ok(Download {
            cipher: ChunkCipher::new(key),
            id,
            size,
            layout,
            hasher: IdHasher::new(),
            received: 0,
            released: 0,
            next: 0,
            pending: Vec::new(),
            failed: None,
        })
    }

    /// Checks the next bytes of the sealed file and releases every chunk
    /// they complete. Bytes beyond the sealed size are [`Damaged::Size`], a
    /// header not of this format [`Damaged::Header`], and a chunk whose tag
    /// does not verify at its index and place [`Damaged::Chunk`]. After an
    /// error the download is over: every later push and its finish give
    /// that error, and starting again takes a new download from
    /// [`Download::received`].
    pub fn push(&mut self, bytes: &[u8]) -> Result<Verified, Stopped> {
        let empty = || Verified {
            sealed: Vec::new(),
            file: Zeroizing::new(Vec::new()),
        };
        if let Some(damaged) = self.failed {
            return Err(Stopped {
                damaged,
                verified: empty(),
            });
        }
        match self.verify(bytes) {
            Ok(verified) => Ok(verified),
            Err(damaged) => {
                self.failed = Some(damaged);
                Err(Stopped {
                    damaged,
                    verified: empty(),
                })
            }
        }
    }

    fn verify(&mut self, bytes: &[u8]) -> Result<Verified, Damaged> {
        let arrived = self.received + (self.pending.len() + bytes.len()) as u64;
        if arrived > self.layout.sealed_size() {
            return Err(Damaged::Size);
        }
        self.pending.extend_from_slice(bytes);
        let mut verified = Verified {
            sealed: Vec::new(),
            file: Zeroizing::new(Vec::new()),
        };
        let mut used = 0;
        loop {
            let rest = &self.pending[used..];
            if self.received == 0 {
                if rest.len() < HEADER_LEN {
                    break;
                }
                if rest[..HEADER_LEN] != sealed_file::header() {
                    return Err(Damaged::Header);
                }
                self.take(&mut verified, HEADER_LEN, &mut used);
                continue;
            }
            if self.next == self.layout.chunks() {
                break;
            }
            let len = self.layout.chunk_len(self.next) + CHUNK_OVERHEAD;
            if rest.len() < len {
                break;
            }
            let opened =
                self.cipher
                    .open(self.next, self.layout.is_last(self.next), &rest[..len])?;
            let keep = (self.size - self.released).min(opened.len() as u64) as usize;
            verified.file.extend_from_slice(&opened[..keep]);
            self.released += keep as u64;
            self.next += 1;
            self.take(&mut verified, len, &mut used);
        }
        self.pending.drain(..used);
        Ok(verified)
    }

    /// Releases the next `len` pending bytes, which verified.
    fn take(&mut self, verified: &mut Verified, len: usize, used: &mut usize) {
        let bytes = &self.pending[*used..*used + len];
        self.hasher.update(bytes);
        verified.sealed.extend_from_slice(bytes);
        self.received += len as u64;
        *used += len;
    }

    /// The sealed bytes that verified and were released so far: where a
    /// broken download resumes.
    pub fn received(&self) -> u64 {
        self.received
    }

    /// Whether every sealed byte has arrived and verified.
    pub fn complete(&self) -> bool {
        self.failed.is_none() && self.received == self.layout.sealed_size()
    }

    /// Compares the parts' hashes with the file id, once the download is
    /// complete: an incomplete download is [`Damaged::Size`], another id
    /// [`Damaged::Id`].
    pub fn finish(self) -> Result<(), Damaged> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        if !self.complete() {
            return Err(Damaged::Size);
        }
        match self.hasher.finish().0 == self.id {
            true => Ok(()),
            false => Err(Damaged::Id),
        }
    }
}
