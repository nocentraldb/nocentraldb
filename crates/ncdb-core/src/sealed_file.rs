//! The sealed file of a stored file, as RFC 0003 defines it ("Sealed
//! file"; RFC 0022, "How a stored file is sealed" and "Format of a sealed
//! file"; Carsten, 2026-12-05, NOC-790).
//!
//! The writer pads the file with zero bytes to the Padmé length, then seals
//! it in chunks of 65,536 bytes of the padded file, the last one shorter:
//!
//! ```text
//! sealed file  = header || chunk 0 || chunk 1 || ... || chunk n-1
//! header       = "nocentraldb/file" || format version 1 (1 byte) ||
//!                suite id (8 bytes, big-endian)                       25 bytes
//! chunk i      = nonce (24 bytes) || ciphertext || tag (16 bytes)
//! chunk subkey = HKDF-SHA256(ikm = the file key, salt = none, info = "nocentraldb/file-chunk")
//! associated data of chunk i = "nocentraldb/file-chunk" || header ||
//!                              i (8 bytes, big-endian) || last (1 byte)
//! part j       = bytes 8,388,608 × j up to 8,388,608 × (j + 1) of the sealed file
//! file id      = SHA-256("nocentraldb/file-id" || SHA-256(part 0) || SHA-256(part 1) || ...)
//! ```
//!
//! Each chunk is XChaCha20-Poly1305 with a random nonce; its associated
//! data names its index and whether it is the last, so chunks can neither
//! be reordered nor cut off (the STREAM construction). An empty file is one
//! empty last chunk. The file id is a hash of the parts' hashes, so the
//! relay checks it from the checksums its object store keeps per part.
//!
//! Every function here works chunk by chunk or part by part, so a member
//! seals, checks and opens a file of 1 GiB without holding it whole;
//! [`seal`] and [`open`] put them together for a file held in memory.

use std::fmt;

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::keys::{self, FileKey};
use crate::redact;
use crate::seal::{NONCE_LEN, SUITE, TAG_LEN};

/// The largest stored file, in bytes before padding: 1 GiB (RFC 0022,
/// "Storing and loading").
pub const LARGEST: u64 = 1_073_741_824;

/// The bytes of the padded file each chunk holds, the last one 0 to this
/// many.
pub const CHUNK: usize = 65_536;

/// The bytes of the sealed file each part holds, the last one fewer.
pub const PART: usize = 8_388_608;

/// The bytes a sealed chunk adds to its plaintext: its nonce and its tag.
pub const CHUNK_OVERHEAD: usize = NONCE_LEN + TAG_LEN;

/// The text that starts the header.
pub const MAGIC: &[u8; 16] = b"nocentraldb/file";

/// The format version in the header.
pub const FORMAT: u8 = 1;

/// The length of the header in front of the chunks.
pub const HEADER_LEN: usize = 25;

/// The chunk subkey's HKDF info, and the start of each chunk's associated
/// data.
pub const CHUNK_CONTEXT: &[u8] = b"nocentraldb/file-chunk";

/// The context string in front of the parts' hashes in the file id.
pub const ID_CONTEXT: &[u8] = b"nocentraldb/file-id";

/// A stored file's id: the hash of its sealed parts' hashes. It is not
/// secret; it shows as 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub [u8; 32]);

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        redact::hex(f, &self.0)
    }
}

impl fmt::Debug for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileId({self})")
    }
}

/// Where the chunks of a file of a given size lie in its sealed file. Every
/// size up to [`LARGEST`] has one; the sizes are not secret, since the
/// relay sees the sealed size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    padded: u64,
    chunks: u64,
}

impl Layout {
    /// The layout of a file of `size` bytes before padding, or `None` above
    /// [`LARGEST`].
    pub fn of(size: u64) -> Option<Layout> {
        if size > LARGEST {
            return None;
        }
        let padded = padme(size);
        let chunks = padded.div_ceil(CHUNK as u64).max(1);
        Some(Layout { padded, chunks })
    }

    /// The size of the padded file.
    pub fn padded(&self) -> u64 {
        self.padded
    }

    /// The number of chunks, at least 1.
    pub fn chunks(&self) -> u64 {
        self.chunks
    }

    /// The size of the sealed file: the header and every chunk.
    pub fn sealed_size(&self) -> u64 {
        HEADER_LEN as u64 + self.padded + self.chunks * CHUNK_OVERHEAD as u64
    }

    /// The number of 8 MiB parts of the sealed file.
    pub fn parts(&self) -> u64 {
        self.sealed_size().div_ceil(PART as u64)
    }

    /// The bytes of the padded file chunk `index` holds: [`CHUNK`] for each
    /// but the last, the rest for the last.
    ///
    /// # Panics
    ///
    /// When `index` is not a chunk of this layout.
    pub fn chunk_len(&self, index: u64) -> usize {
        assert!(index < self.chunks, "chunk {index} of {}", self.chunks);
        let rest = self.padded - index * CHUNK as u64;
        usize::try_from(rest.min(CHUNK as u64)).expect("a chunk fits in memory")
    }

    /// Whether chunk `index` is the last.
    pub fn is_last(&self, index: u64) -> bool {
        index + 1 == self.chunks
    }

    /// Where chunk `index` starts in the sealed file. Each chunk but the
    /// last takes [`CHUNK`] and [`CHUNK_OVERHEAD`] bytes.
    pub fn chunk_start(&self, index: u64) -> u64 {
        HEADER_LEN as u64 + index * (CHUNK + CHUNK_OVERHEAD) as u64
    }
}

/// Why a sealed file does not open. A member reports each as `damaged`; none
/// carries a key or a byte of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damaged {
    /// Its length is not the sealed size of the size the reference gives,
    /// or that size is above [`LARGEST`].
    Size,
    /// Its header is not this format's and suite's.
    Header,
    /// Its parts do not hash to the id the reference gives.
    Id,
    /// This chunk does not open at its index and place: a changed byte,
    /// another key, a chunk moved or a file cut off.
    Chunk(u64),
}

impl fmt::Display for Damaged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Damaged::Size => f.write_str("the sealed file's length does not match its size"),
            Damaged::Header => f.write_str("the sealed file's header is not format 1 of suite 1"),
            Damaged::Id => f.write_str("the sealed file does not hash to its file id"),
            Damaged::Chunk(index) => write!(f, "chunk {index} of the sealed file does not open"),
        }
    }
}

impl std::error::Error for Damaged {}

/// A file above [`LARGEST`], refused before a byte is sealed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLarge;

impl fmt::Display for TooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a stored file holds at most 1 GiB")
    }
}

impl std::error::Error for TooLarge {}

/// A sealed file and its id.
pub struct Sealed {
    /// The sealed bytes: the header and every chunk.
    pub bytes: Vec<u8>,
    /// The file id of those bytes.
    pub id: FileId,
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealed")
            .field("bytes", &redact::Size(self.bytes.len(), "bytes"))
            .field("id", &self.id)
            .finish()
    }
}

/// Hashes the sealed bytes as they come, in any pieces, into each 8 MiB
/// part's SHA-256 and the file id.
pub struct IdHasher {
    part: Sha256,
    filled: usize,
    parts: Vec<[u8; 32]>,
}

impl IdHasher {
    /// A hasher that has seen no byte yet.
    pub fn new() -> IdHasher {
        IdHasher {
            part: Sha256::new(),
            filled: 0,
            parts: Vec::new(),
        }
    }

    /// Hashes the next sealed bytes.
    pub fn update(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.filled == PART {
                self.end_part();
            }
            let take = bytes.len().min(PART - self.filled);
            self.part.update(&bytes[..take]);
            self.filled += take;
            bytes = &bytes[take..];
        }
    }

    fn end_part(&mut self) {
        let part = std::mem::replace(&mut self.part, Sha256::new());
        self.parts.push(part.finalize().into());
        self.filled = 0;
    }

    /// The file id and the hash of each part, in order. A sealed file is
    /// never empty, so a hasher that saw no byte gives one part, the hash
    /// of nothing.
    pub fn finish(mut self) -> (FileId, Vec<[u8; 32]>) {
        if self.filled > 0 || self.parts.is_empty() {
            self.end_part();
        }
        (file_id(&self.parts), self.parts)
    }
}

impl Default for IdHasher {
    fn default() -> IdHasher {
        IdHasher::new()
    }
}

/// Seals and opens the chunks of one stored file under its file key's
/// chunk subkey, which it wipes when dropped.
pub struct ChunkCipher(XChaCha20Poly1305);

impl ChunkCipher {
    /// The cipher of `key`'s chunk subkey.
    pub fn new(key: &FileKey) -> ChunkCipher {
        let mut subkey = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(None, key.bytes())
            .expand(CHUNK_CONTEXT, subkey.as_mut())
            .expect("32 bytes are a valid HKDF-SHA256 length");
        ChunkCipher(XChaCha20Poly1305::new(&(*subkey).into()))
    }

    /// Seals chunk `index` of the padded file, with a random nonce.
    ///
    /// # Panics
    ///
    /// When `plaintext` is longer than [`CHUNK`], or the platform has no
    /// secure random generator.
    pub fn seal(&self, index: u64, last: bool, plaintext: &[u8]) -> Vec<u8> {
        self.seal_with_nonce(index, last, plaintext, *keys::random::<NONCE_LEN>())
    }

    /// [`ChunkCipher::seal`] with a given nonce, for test vectors. A nonce
    /// must never be used twice under one key.
    ///
    /// # Panics
    ///
    /// When `plaintext` is longer than [`CHUNK`].
    pub fn seal_with_nonce(
        &self,
        index: u64,
        last: bool,
        plaintext: &[u8],
        nonce: [u8; NONCE_LEN],
    ) -> Vec<u8> {
        assert!(plaintext.len() <= CHUNK, "a chunk holds at most 64 KiB");
        let ciphertext = self
            .0
            .encrypt(
                &nonce.into(),
                Payload {
                    msg: plaintext,
                    aad: &associated_data(index, last),
                },
            )
            .expect("a chunk is far below XChaCha20-Poly1305's length limit");
        [nonce.as_slice(), &ciphertext].concat()
    }

    /// Opens chunk `index`, nonce, ciphertext and tag, to its bytes of the
    /// padded file, only once its tag verifies.
    pub fn open(&self, index: u64, last: bool, chunk: &[u8]) -> Result<Zeroizing<Vec<u8>>, Damaged> {
        if chunk.len() < CHUNK_OVERHEAD || chunk.len() > CHUNK + CHUNK_OVERHEAD {
            return Err(Damaged::Chunk(index));
        }
        let (nonce, ciphertext) = chunk.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at the nonce's length");
        self.0
            .decrypt(
                &nonce.into(),
                Payload {
                    msg: ciphertext,
                    aad: &associated_data(index, last),
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| Damaged::Chunk(index))
    }
}

/// The length the Padmé rule pads a file of `size` bytes to (Nikitin et
/// al., PETS 2019): it keeps the top bits of the length, about the
/// logarithm of its logarithm, and rounds the rest up. It pads at most
/// 12 %, and a file of 0 or 1 byte not at all.
pub fn padme(size: u64) -> u64 {
    if size <= 1 {
        return size;
    }
    let e = u64::from(size.ilog2());
    let s = u64::from(e.ilog2()) + 1;
    let mask = (1u64 << (e - s)) - 1;
    (size + mask) & !mask
}

/// The sealed size of a file of [`LARGEST`] bytes, the largest sealed file
/// the relay accepts: 129 parts.
pub fn largest_sealed_size() -> u64 {
    Layout::of(LARGEST)
        .expect("the largest file has a layout")
        .sealed_size()
}

/// The header of format 1 in suite 1.
pub fn header() -> [u8; HEADER_LEN] {
    let mut header = [0; HEADER_LEN];
    header[..16].copy_from_slice(MAGIC);
    header[16] = FORMAT;
    header[17..].copy_from_slice(&SUITE.to_be_bytes());
    header
}

/// The associated data of chunk `index`: the context, the header, the
/// index and whether it is the last.
pub fn associated_data(index: u64, last: bool) -> Vec<u8> {
    let mut ad = Vec::with_capacity(CHUNK_CONTEXT.len() + HEADER_LEN + 9);
    ad.extend_from_slice(CHUNK_CONTEXT);
    ad.extend_from_slice(&header());
    ad.extend_from_slice(&index.to_be_bytes());
    ad.push(u8::from(last));
    ad
}

/// The file id of a sealed file whose parts hash to `parts`, in order: what
/// the relay computes from its object store's checksums.
pub fn file_id(parts: &[[u8; 32]]) -> FileId {
    let mut hash = Sha256::new();
    hash.update(ID_CONTEXT);
    for part in parts {
        hash.update(part);
    }
    FileId(hash.finalize().into())
}

/// Pads and seals `file` under `key`, with a random nonce for each chunk.
///
/// # Panics
///
/// When the platform has no secure random generator.
pub fn seal(key: &FileKey, file: &[u8]) -> Result<Sealed, TooLarge> {
    seal_with_nonces(key, file, |_| *keys::random::<NONCE_LEN>())
}

/// [`seal`] with the nonce of chunk i from `nonce(i)`, for test vectors. A
/// nonce must never be used twice under one key.
pub fn seal_with_nonces(
    key: &FileKey,
    file: &[u8],
    mut nonce: impl FnMut(u64) -> [u8; NONCE_LEN],
) -> Result<Sealed, TooLarge> {
    let size = u64::try_from(file.len()).map_err(|_| TooLarge)?;
    let layout = Layout::of(size).ok_or(TooLarge)?;
    let cipher = ChunkCipher::new(key);
    let mut bytes = Vec::with_capacity(
        usize::try_from(layout.sealed_size()).expect("a file in memory fits its sealed size"),
    );
    bytes.extend_from_slice(&header());
    let mut chunk = Zeroizing::new(Vec::with_capacity(CHUNK));
    for index in 0..layout.chunks() {
        let start = usize::try_from(index).expect("a file in memory") * CHUNK;
        let len = layout.chunk_len(index);
        chunk.clear();
        if start < file.len() {
            chunk.extend_from_slice(&file[start..file.len().min(start + len)]);
        }
        chunk.resize(len, 0);
        let sealed = cipher.seal_with_nonce(index, layout.is_last(index), &chunk, nonce(index));
        bytes.extend_from_slice(&sealed);
    }
    let mut hasher = IdHasher::new();
    hasher.update(&bytes);
    let (id, _) = hasher.finish();
    Ok(Sealed { bytes, id })
}

/// Opens `sealed`, the sealed file a reference names by `id` and `size`,
/// to the file without its padding. It checks the length, the header and
/// the id first, then opens each chunk only once its tag verifies.
pub fn open(key: &FileKey, id: FileId, size: u64, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, Damaged> {
    let layout = Layout::of(size).ok_or(Damaged::Size)?;
    if sealed.len() as u64 != layout.sealed_size() {
        return Err(Damaged::Size);
    }
    if sealed[..HEADER_LEN] != header() {
        return Err(Damaged::Header);
    }
    let mut hasher = IdHasher::new();
    hasher.update(sealed);
    if hasher.finish().0 != id {
        return Err(Damaged::Id);
    }
    let cipher = ChunkCipher::new(key);
    let size = usize::try_from(size).map_err(|_| Damaged::Size)?;
    let mut file = Zeroizing::new(Vec::with_capacity(size));
    for index in 0..layout.chunks() {
        let start = usize::try_from(layout.chunk_start(index)).map_err(|_| Damaged::Size)?;
        let end = start + layout.chunk_len(index) + CHUNK_OVERHEAD;
        let chunk = cipher.open(index, layout.is_last(index), &sealed[start..end])?;
        file.extend_from_slice(&chunk);
    }
    file.truncate(size);
    Ok(file)
}
