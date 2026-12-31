//! Sealing a stored file as it is read (RFC 0022, "How a stored file is
//! sealed" and "On a member"; RFC 0003, "Sealed file").
//!
//! `space.files.add` takes a file of up to 1 GiB, from a reader natively or
//! a `Blob` in a browser, and must not hold it whole. [`Sealer`] takes the
//! file's bytes in any pieces and hands out the sealed bytes as each chunk
//! of 64 KiB is whole: first the header, then each chunk, and the padding
//! and the last chunk once the last byte of the file has arrived. Its
//! output, joined, is what [`sealed_file::seal`] gives for the same file,
//! key and nonces, and [`Sealer::finish`] gives the same file id. The size
//! must be known before the first byte, since the Padmé length and the
//! last chunk's flag follow from it.

use std::fmt;

use zeroize::Zeroizing;

use crate::keys::{self, FileKey};
use crate::seal::NONCE_LEN;
use crate::sealed_file::{self, CHUNK, ChunkCipher, FileId, IdHasher, Layout, TooLarge};
use crate::texts;

/// Where a sealer takes each chunk's nonce from.
type Nonces = Box<dyn FnMut(u64) -> [u8; NONCE_LEN] + Send>;

/// Seals one stored file from its bytes as they come.
pub struct Sealer {
    cipher: ChunkCipher,
    nonce: Nonces,
    layout: Layout,
    size: u64,
    hasher: IdHasher,
    /// Bytes of the file taken so far.
    taken: u64,
    /// The next chunk to seal.
    next: u64,
    /// Bytes of the file taken for the next chunk, not yet sealed.
    pending: Zeroizing<Vec<u8>>,
    /// Whether the header has been handed out.
    started: bool,
}

/// More bytes than the size the sealer was given, or fewer at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Length;

impl fmt::Display for Length {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(texts::FILE_SEAL_LENGTH)
    }
}

impl std::error::Error for Length {}

/// What a sealer gives once every byte of the file has arrived.
pub(crate) struct Finished {
    /// The sealed bytes not handed out yet.
    pub(crate) tail: Vec<u8>,
    /// The file id.
    pub(crate) id: FileId,
    /// The hash of each part, in order.
    pub(crate) parts: Vec<[u8; 32]>,
}

impl Sealer {
    /// A sealer of a file of `size` bytes under `key`, with a random nonce
    /// for each chunk; a size above 1 GiB is refused before a byte is
    /// sealed.
    ///
    /// # Panics
    ///
    /// When it seals and the platform has no secure random generator.
    pub fn new(key: &FileKey, size: u64) -> Result<Sealer, TooLarge> {
        Sealer::with_nonces(key, size, |_| *keys::random::<NONCE_LEN>())
    }

    /// [`Sealer::new`] with the nonce of chunk i from `nonce(i)`, for test
    /// vectors. A nonce must never be used twice under one key.
    pub fn with_nonces(
        key: &FileKey,
        size: u64,
        nonce: impl FnMut(u64) -> [u8; NONCE_LEN] + Send + 'static,
    ) -> Result<Sealer, TooLarge> {
        let layout = Layout::of(size).ok_or(TooLarge)?;
        Ok(Sealer {
            cipher: ChunkCipher::new(key),
            nonce: Box::new(nonce),
            layout,
            size,
            hasher: IdHasher::new(),
            taken: 0,
            next: 0,
            pending: Zeroizing::new(Vec::with_capacity(CHUNK)),
            started: false,
        })
    }

    /// Seals the next bytes of the file, and gives the sealed bytes of the
    /// chunks they complete, after the header on the first call. More bytes
    /// than the size are refused, and nothing of them is sealed.
    pub fn push(&mut self, mut bytes: &[u8]) -> Result<Vec<u8>, Length> {
        if self.taken + bytes.len() as u64 > self.size {
            return Err(Length);
        }
        let mut out = Vec::new();
        if !self.started {
            out.extend_from_slice(&sealed_file::header());
            self.started = true;
        }
        self.taken += bytes.len() as u64;
        while !bytes.is_empty() {
            let take = bytes.len().min(CHUNK - self.pending.len());
            self.pending.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.pending.len() == CHUNK && !self.layout.is_last(self.next) {
                self.seal_pending(&mut out);
            }
        }
        if self.taken == self.size {
            self.pad(&mut out);
        }
        self.hasher.update(&out);
        Ok(out)
    }

    /// Seals the padding after the file's last byte, and every chunk left.
    fn pad(&mut self, out: &mut Vec<u8>) {
        while self.next < self.layout.chunks() {
            let len = self.layout.chunk_len(self.next);
            self.pending.resize(len, 0);
            self.seal_pending(out);
        }
    }

    fn seal_pending(&mut self, out: &mut Vec<u8>) {
        let index = self.next;
        let sealed = self.cipher.seal_with_nonce(
            index,
            self.layout.is_last(index),
            &self.pending,
            (self.nonce)(index),
        );
        out.extend_from_slice(&sealed);
        self.pending.clear();
        self.next += 1;
    }

    /// The sealed bytes not handed out yet and the file id, once every byte
    /// of the file has arrived; fewer bytes than the size are refused.
    pub fn finish(self) -> Result<(Vec<u8>, FileId), Length> {
        let finished = self.finish_parts()?;
        Ok((finished.tail, finished.id))
    }

    /// [`Sealer::finish`], and the hash of each part, in order.
    pub(crate) fn finish_parts(mut self) -> Result<Finished, Length> {
        if self.taken != self.size {
            return Err(Length);
        }
        // An empty file has no byte to push: its header and its one empty
        // chunk come here.
        let tail = match self.next == 0 && self.size == 0 {
            true => self.push(&[])?,
            false => Vec::new(),
        };
        let (id, parts) = self.hasher.finish();
        Ok(Finished { tail, id, parts })
    }
}
