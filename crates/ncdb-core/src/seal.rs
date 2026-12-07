//! Signing and sealing a change, as RFC 0003 defines it ("How a member
//! signs and encrypts a change"), for suite 1.
//!
//! Sealing pads the payload map to a multiple of 256 bytes (RFC 0002,
//! "Padding"),
//! encrypts it with XChaCha20-Poly1305 under the content key of the space
//! key generation, with every header field except the payload as associated
//! data, and then signs the header bytes, ciphertext included, with the
//! author's Ed25519 key: encrypt-then-sign. Opening verifies the signature
//! with `verify_strict` and then decrypts.
//!
//! The bytes below are RFC 0003's "Sealed payload", which the owner decided
//! (Carsten, 2026-11-08, NOC-30).
//!
//! The content key is HKDF-SHA256 of the space key, without salt, with the
//! info `"nocentraldb/content-key" || space id (16 bytes) || key generation
//! (8 bytes, big-endian) || suite id (8 bytes, big-endian)`. The payload
//! bytes in header key 6 are the 24-byte nonce followed by the ciphertext
//! and its 16-byte tag. The associated data is the canonical encoding of the
//! header map without key 6.

use std::fmt;

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, AeadInOut, KeyInit, Payload as Aad};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::change::{Change, ChangeError, Header, Kind, Payload, PayloadTips};
use crate::ids::SpaceId;
use crate::keys::{self, MemberKey, MemberPublicKey, SpaceKey};
use crate::texts;

/// Suite 1 of RFC 0003: Ed25519, HPKE with X25519, XChaCha20-Poly1305,
/// HKDF-SHA256 and SHA-256.
pub const SUITE: u64 = 1;

/// Every sealed payload is padded to a multiple of this many bytes before
/// encryption (RFC 0002, "Padding").
pub const PADDING_BLOCK: usize = 256;

/// The length of the random nonce in front of the ciphertext.
pub const NONCE_LEN: usize = 24;

/// The length of the authentication tag behind the ciphertext.
pub const TAG_LEN: usize = 16;

/// The context string in front of the content key's HKDF info.
pub const CONTENT_KEY_CONTEXT: &[u8] = b"nocentraldb/content-key";

/// Why a change does not verify or does not open. Each variant names the
/// step that failed; none carries a key, a ciphertext or a plaintext.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// The change is not sealed (kind 0), so there is nothing to decrypt.
    NotSealed(u64),
    /// The change uses a suite this core does not know.
    UnknownSuite(u64),
    /// The header's author is not the member id of the given public keys.
    AuthorMismatch,
    /// The author's Ed25519 public key is not a valid key.
    AuthorKey,
    /// The signature does not verify, strictly, over the header bytes.
    Signature,
    /// The payload does not decrypt under the content key the header names.
    Decryption,
    /// The decrypted bytes are not a payload map.
    Payload(ChangeError),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::NotSealed(kind) => f.write_str(&texts::open_not_sealed(kind)),
            OpenError::UnknownSuite(suite) => f.write_str(&texts::open_unknown_suite(suite)),
            OpenError::AuthorMismatch => f.write_str(texts::OPEN_AUTHOR_MISMATCH),
            OpenError::AuthorKey => f.write_str(texts::OPEN_AUTHOR_KEY),
            OpenError::Signature => f.write_str(texts::OPEN_SIGNATURE),
            OpenError::Decryption => f.write_str(texts::OPEN_DECRYPTION),
            OpenError::Payload(error) => f.write_str(&texts::open_payload(error)),
        }
    }
}

impl std::error::Error for OpenError {}

/// The header signed by the author: the change of these header bytes and
/// their Ed25519 signature.
pub fn sign(author: &MemberKey, header: Header) -> Change {
    let header_bytes = header.encode();
    let signature = author.signing().sign(&header_bytes);
    Change::signed(header, &header_bytes, &signature.to_bytes())
}

/// Verifies the change's signature against the author's public keys,
/// strictly, without any space key. This is what the relay can check.
pub fn verify(change: &Change, author: &MemberPublicKey) -> Result<(), OpenError> {
    if change.header().author != author.id() {
        return Err(OpenError::AuthorMismatch);
    }
    let key = VerifyingKey::from_bytes(&author.signing).map_err(|_| OpenError::AuthorKey)?;
    let signature = Signature::from_slice(change.signature()).map_err(|_| OpenError::Signature)?;
    key.verify_strict(change.header_bytes(), &signature)
        .map_err(|_| OpenError::Signature)
}

/// The payload, padded as sealing pads it: the canonical encoding is a
/// multiple of [`PADDING_BLOCK`] bytes.
pub fn pad(payload: &Payload) -> Payload {
    let mut padded = payload.clone();
    padded.padding = padding(payload, payload.unpadded_length()).map(|zeros| vec![0; zeros]);
    padded
}

/// How many zero bytes of padding (key 5) make the payload's encoding a
/// multiple of [`PADDING_BLOCK`] bytes, or `None` when its `length`
/// bytes without padding are one. The lengths are counted, not encoded: the padding entry costs
/// its key, the byte string's length and the zeros, and the map's own
/// length may grow by a byte.
fn padding(payload: &Payload, length: usize) -> Option<usize> {
    if length.is_multiple_of(PADDING_BLOCK) {
        return None;
    }
    let with = |zeros: usize| length + padded_growth(payload, zeros);
    // The encoding with empty padding; n zero bytes add n, and from 24 and
    // 256 bytes on one and two more for the byte string's length.
    let base = with(0);
    let mut target = length.next_multiple_of(PADDING_BLOCK);
    loop {
        for growth in [0, 1, 2, 4] {
            let Some(zeros) = target.checked_sub(base + growth) else {
                continue;
            };
            if with(zeros) == target {
                return Some(zeros);
            }
        }
        target += PADDING_BLOCK;
    }
}

/// How many bytes `zeros` bytes of padding add to the payload's encoding:
/// the padding entry's key, the byte string's length and the zeros, and a
/// byte more for the map's own length where it grows.
fn padded_growth(payload: &Payload, zeros: usize) -> usize {
    let entries = payload.entries_without_padding();
    head(entries + 1) - head(entries) + 1 + head(zeros) + zeros
}

/// The bytes of a CBOR head that carries the number `n`.
fn head(n: usize) -> usize {
    match n {
        0..24 => 1,
        24..256 => 2,
        256..65_536 => 3,
        _ if u32::try_from(n).is_ok() => 5,
        _ => 9,
    }
}

/// Seals and signs a payload: a sealed change (kind 0) of suite 1 in this
/// space, by this author, with this sequence number, under this generation
/// of the space key. The nonce comes from the platform's secure generator.
pub fn seal(
    author: &MemberKey,
    space_key: &SpaceKey,
    space: SpaceId,
    sequence: u64,
    key_generation: u64,
    payload: &Payload,
) -> Change {
    let nonce = keys::random::<NONCE_LEN>();
    seal_with_nonce(
        author,
        space_key,
        space,
        sequence,
        key_generation,
        payload,
        *nonce,
    )
}

/// [`seal`] with a given nonce, for test vectors. A nonce must never be
/// used twice under one content key; outside test vectors, use [`seal`].
pub fn seal_with_nonce(
    author: &MemberKey,
    space_key: &SpaceKey,
    space: SpaceId,
    sequence: u64,
    key_generation: u64,
    payload: &Payload,
    nonce: [u8; NONCE_LEN],
) -> Change {
    let mut header = Header::new(
        space,
        author.id(),
        sequence,
        key_generation,
        Kind::SEALED,
        Vec::new(),
        SUITE,
    );
    // One buffer, sized once, so that no reallocation leaves plaintext
    // behind in freed memory: the nonce, then the padded payload, which is
    // encrypted where it lies, then the tag (NOC-422).
    let unpadded = payload.unpadded_length();
    let zeros = padding(payload, unpadded).map(|zeros| vec![0; zeros]);
    let length = unpadded
        + zeros
            .as_ref()
            .map_or(0, |zeros| padded_growth(payload, zeros.len()));
    let mut sealed = Vec::with_capacity(NONCE_LEN + length + TAG_LEN);
    sealed.extend_from_slice(&nonce);
    payload.encode_padded_into(zeros.as_deref(), &mut sealed);
    debug_assert_eq!(sealed.len(), NONCE_LEN + length);
    let tag = cipher(space_key, &header)
        .encrypt_inout_detached(
            &nonce.into(),
            &header.associated_data(),
            (&mut sealed[NONCE_LEN..]).into(),
        )
        .expect("a payload is far below XChaCha20-Poly1305's length limit");
    sealed.extend_from_slice(&tag);
    header.payload = sealed;
    sign(author, header)
}

/// Verifies a sealed change and decrypts its payload with the space key of
/// the generation its header names.
pub fn open(
    change: &Change,
    author: &MemberPublicKey,
    space_key: &SpaceKey,
) -> Result<Payload, OpenError> {
    Payload::decode(&plaintext(change, author, space_key)?).map_err(OpenError::Payload)
}

/// The clock and dependencies of a sealed change this device verified
/// when it folded it: its payload decrypted as [`open`] decrypts it, its
/// signature not checked again (NOC-859), and of the payload only the
/// clock and the dependencies decoded (NOC-855). What the tips of a log
/// read of a change it folded.
pub fn open_tips(change: &Change, space_key: &SpaceKey) -> Result<PayloadTips, OpenError> {
    PayloadTips::decode(&decrypt(change, space_key)?).map_err(OpenError::Payload)
}

/// A sealed change verified, and its payload decrypted.
fn plaintext(
    change: &Change,
    author: &MemberPublicKey,
    space_key: &SpaceKey,
) -> Result<Zeroizing<Vec<u8>>, OpenError> {
    sealed_in_suite(change.header())?;
    verify(change, author)?;
    decrypt(change, space_key)
}

/// Whether the header is a sealed change's of this suite.
fn sealed_in_suite(header: &Header) -> Result<(), OpenError> {
    if header.kind != Kind::SEALED {
        return Err(OpenError::NotSealed(header.kind.0));
    }
    if header.suite != SUITE {
        return Err(OpenError::UnknownSuite(header.suite));
    }
    Ok(())
}

/// A sealed change's payload decrypted, its signature not checked.
fn decrypt(change: &Change, space_key: &SpaceKey) -> Result<Zeroizing<Vec<u8>>, OpenError> {
    let header = change.header();
    sealed_in_suite(header)?;
    let Some((nonce, ciphertext)) = header.payload.split_at_checked(NONCE_LEN) else {
        return Err(OpenError::Decryption);
    };
    let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at the nonce length");
    Ok(Zeroizing::new(
        cipher(space_key, header)
            .decrypt(
                &nonce.into(),
                Aad {
                    msg: ciphertext,
                    aad: &header.associated_data(),
                },
            )
            .map_err(|_| OpenError::Decryption)?,
    ))
}

/// The cipher under the content key of the header's space, key generation
/// and suite: HKDF-SHA256 of the space key, without salt, with the info
/// `"nocentraldb/content-key" || space id || key generation || suite id`,
/// both numbers as 8 bytes, big-endian.
fn cipher(space_key: &SpaceKey, header: &Header) -> XChaCha20Poly1305 {
    let mut info = Vec::with_capacity(CONTENT_KEY_CONTEXT.len() + 16 + 8 + 8);
    info.extend_from_slice(CONTENT_KEY_CONTEXT);
    info.extend_from_slice(&header.space.0);
    info.extend_from_slice(&header.key_generation.to_be_bytes());
    info.extend_from_slice(&header.suite.to_be_bytes());
    let mut content_key = Zeroizing::new([0; 32]);
    Hkdf::<Sha256>::new(None, space_key.bytes())
        .expand(&info, content_key.as_mut())
        .expect("32 bytes are far below HKDF-SHA256's output limit");
    XChaCha20Poly1305::new(&(*content_key).into())
}
