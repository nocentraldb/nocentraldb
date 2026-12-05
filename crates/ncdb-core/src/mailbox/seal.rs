//! The mailbox key and the two seals of RFC 0019 ("The mailbox key" and
//! "The request and the answer").
//!
//! Every device of an account derives the same X25519 key pair from the
//! account key: HKDF-SHA256 over the account key's 32-byte Ed25519 seed,
//! with no salt and the info `"nocentraldb/pairing-mailbox-key"`, gives the
//! mailbox seed, and HPKE's DeriveKeyPair of DHKEM(X25519, HKDF-SHA256)
//! turns it into the key pair (RFC 9180, section 7.1.3).
//!
//! A request is the new device's invitation, padded to 269 bytes behind a
//! 2-byte big-endian length, sealed with RFC 0003's HPKE suite in base mode
//! to the mailbox key under `"nocentraldb/pairing-request" || recovery key
//! || statement number (8 bytes, big-endian)`: 317 bytes. An answer is RFC
//! 0010's pairing answer, padded to 350 bytes the same way, sealed to the
//! new device's agreement key under `"nocentraldb/pairing-answer" ||
//! recovery key || the new device's member id`: 398 bytes. Neither has
//! associated data. Opening checks the length, the seal, the length field
//! and that every padding byte is zero.

use std::fmt;

use ed25519_dalek::SigningKey;
use hkdf::Hkdf;
use hpke::{Kem, Serializable};
use sha2::Sha256;
use zeroize::Zeroizing;

use super::{MailboxRecord, SEALED_ANSWER, SEALED_REQUEST};
use crate::envelope::{self, suite};
use crate::ids::MemberId;
use crate::keys::{self, MemberKey, MemberPublicKey};
use crate::membership::AccountKeyStatement;
use crate::texts;

/// The info of the HKDF that derives the mailbox seed.
pub const MAILBOX_KEY_CONTEXT: &[u8] = b"nocentraldb/pairing-mailbox-key";

/// The context string in front of a request's HPKE info.
pub const REQUEST_CONTEXT: &[u8] = b"nocentraldb/pairing-request";

/// The context string in front of an answer's HPKE info.
pub const ANSWER_CONTEXT: &[u8] = b"nocentraldb/pairing-answer";

/// The padded plaintext of a request: the length field and the longest
/// invitation pairing takes.
const REQUEST_PLAINTEXT: usize = 269;

/// The padded plaintext of an answer: the length field and the longest
/// answer, a device's with a link.
const ANSWER_PLAINTEXT: usize = 350;

/// HPKE's encapsulated key, an X25519 public key.
const ENCAPSULATED: usize = 32;

/// An account's mailbox key pair, derived from the account key. Its
/// `Debug` output shows only the public half, and its secret is wiped when
/// it is dropped.
pub struct MailboxKey {
    secret: Zeroizing<[u8; 32]>,
    public: [u8; 32],
}

impl MailboxKey {
    /// The mailbox key of the account whose key is `account`.
    pub fn derive(account: &SigningKey) -> MailboxKey {
        let seed = Zeroizing::new(account.to_bytes());
        let mut mailbox_seed = Zeroizing::new([0u8; 32]);
        Hkdf::<Sha256>::new(None, seed.as_slice())
            .expand(MAILBOX_KEY_CONTEXT, mailbox_seed.as_mut_slice())
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        let (private, public) = <suite::Kem as Kem>::derive_keypair(mailbox_seed.as_slice());
        let mut secret = Zeroizing::new([0u8; 32]);
        secret.copy_from_slice(&private.to_bytes());
        MailboxKey {
            secret,
            public: public.to_bytes().into(),
        }
    }

    /// The X25519 public key a request is sealed to.
    pub fn public(&self) -> [u8; 32] {
        self.public
    }
}

impl fmt::Debug for MailboxKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Hex<'a>(&'a [u8]);
        impl fmt::Debug for Hex<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                crate::redact::hex(f, self.0)
            }
        }
        f.debug_struct("MailboxKey")
            .field("public", &Hex(&self.public))
            .finish_non_exhaustive()
    }
}

impl MailboxRecord {
    /// The record a device of the account publishes: the mailbox key the
    /// account key derives, signed by the account key, with `statement`,
    /// which names that account key. An Ed25519 signature is deterministic,
    /// so every device signs the same bytes.
    pub fn sign(account: &SigningKey, statement: AccountKeyStatement) -> MailboxRecord {
        let mut record = MailboxRecord {
            statement,
            mailbox_key: MailboxKey::derive(account).public(),
            signature: [0; 64],
        };
        record.signature = ed25519_dalek::Signer::sign(account, &record.digest()).to_bytes();
        record
    }
}

/// Why a request or an answer is not sealed or does not open. No variant
/// carries a key or a sealed byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SealError {
    /// What is to be sealed does not fit the padded plaintext.
    TooLong,
    /// The recipient's X25519 key is not one HPKE can seal to.
    RecipientKey,
    /// The sealed bytes are not 317 bytes for a request or 398 for an
    /// answer.
    Length,
    /// HPKE does not open them with this key under this info, or the
    /// plaintext's length field or padding does not hold.
    Open,
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SealError::TooLong => texts::PAIRING_SEAL_TOO_LONG,
            SealError::RecipientKey => texts::PAIRING_SEAL_RECIPIENT_KEY,
            SealError::Length => texts::PAIRING_SEAL_LENGTH,
            SealError::Open => texts::PAIRING_SEAL_OPEN,
        })
    }
}

impl std::error::Error for SealError {}

/// A request's HPKE info: the context, the account's recovery key and the
/// number of the statement that names the key it was sealed to.
pub fn request_info(identity: &[u8; 32], number: u64) -> Vec<u8> {
    let mut info = Vec::with_capacity(REQUEST_CONTEXT.len() + 32 + 8);
    info.extend_from_slice(REQUEST_CONTEXT);
    info.extend_from_slice(identity);
    info.extend_from_slice(&number.to_be_bytes());
    info
}

/// An answer's HPKE info: the context, the account's recovery key and the
/// new device's member id.
pub fn answer_info(identity: &[u8; 32], member: MemberId) -> Vec<u8> {
    let mut info = Vec::with_capacity(ANSWER_CONTEXT.len() + 32 + 32);
    info.extend_from_slice(ANSWER_CONTEXT);
    info.extend_from_slice(identity);
    info.extend_from_slice(&member.0);
    info
}

/// Seals `invitation` to the mailbox key of `record`, for the account and
/// the statement number the record names. The caller checked the record
/// against the identity it was given ([`MailboxRecord::verify`]).
///
/// # Panics
///
/// When the platform has no secure generator.
pub fn seal_request(
    record: &MailboxRecord,
    invitation: &[u8],
) -> Result<[u8; SEALED_REQUEST], SealError> {
    seal_request_with_ephemeral(record, invitation, *keys::random::<32>())
}

/// [`seal_request`] with the ephemeral key derived from `ikm`, for test
/// vectors. An ephemeral key must never be used twice.
pub fn seal_request_with_ephemeral(
    record: &MailboxRecord,
    invitation: &[u8],
    ikm: [u8; 32],
) -> Result<[u8; SEALED_REQUEST], SealError> {
    let info = request_info(&record.statement.recovery_key, record.statement.number);
    seal(
        invitation,
        REQUEST_PLAINTEXT,
        &info,
        &record.mailbox_key,
        ikm,
    )
}

/// Opens a request sealed to `key` for the account `identity` and its
/// statement `number`: the invitation's bytes.
pub fn open_request(
    key: &MailboxKey,
    identity: &[u8; 32],
    number: u64,
    sealed: &[u8],
) -> Result<Vec<u8>, SealError> {
    if sealed.len() != SEALED_REQUEST {
        return Err(SealError::Length);
    }
    open(sealed, &request_info(identity, number), &key.secret)
}

/// Seals RFC 0010's pairing answer `answer` to the agreement key of the
/// new device `recipient`, for the account `identity`.
///
/// # Panics
///
/// When the platform has no secure generator.
pub fn seal_answer(
    recipient: &MemberPublicKey,
    identity: &[u8; 32],
    answer: &[u8],
) -> Result<[u8; SEALED_ANSWER], SealError> {
    seal_answer_with_ephemeral(recipient, identity, answer, *keys::random::<32>())
}

/// [`seal_answer`] with the ephemeral key derived from `ikm`, for test
/// vectors. An ephemeral key must never be used twice.
pub fn seal_answer_with_ephemeral(
    recipient: &MemberPublicKey,
    identity: &[u8; 32],
    answer: &[u8],
    ikm: [u8; 32],
) -> Result<[u8; SEALED_ANSWER], SealError> {
    let info = answer_info(identity, recipient.id());
    seal(answer, ANSWER_PLAINTEXT, &info, &recipient.agreement, ikm)
}

/// Opens an answer sealed to `member` for the account `identity`: the
/// pairing answer's bytes.
pub fn open_answer(
    member: &MemberKey,
    identity: &[u8; 32],
    sealed: &[u8],
) -> Result<Vec<u8>, SealError> {
    if sealed.len() != SEALED_ANSWER {
        return Err(SealError::Length);
    }
    open(
        sealed,
        &answer_info(identity, member.id()),
        member.agreement(),
    )
}

/// Pads `data` to `size` bytes behind its 2-byte length and seals it.
fn seal<const N: usize>(
    data: &[u8],
    size: usize,
    info: &[u8],
    recipient: &[u8; 32],
    ikm: [u8; 32],
) -> Result<[u8; N], SealError> {
    if data.len() > size - 2 {
        return Err(SealError::TooLong);
    }
    let mut plaintext = Zeroizing::new(vec![0u8; size]);
    let length = u16::try_from(data.len()).map_err(|_| SealError::TooLong)?;
    plaintext[..2].copy_from_slice(&length.to_be_bytes());
    plaintext[2..2 + data.len()].copy_from_slice(data);
    let (encapsulated, ciphertext) =
        envelope::seal_to(&plaintext, info, recipient, ikm).map_err(|_| SealError::RecipientKey)?;
    let mut sealed = [0u8; N];
    if encapsulated.len() + ciphertext.len() != N {
        return Err(SealError::Length);
    }
    sealed[..ENCAPSULATED].copy_from_slice(&encapsulated);
    sealed[ENCAPSULATED..].copy_from_slice(&ciphertext);
    Ok(sealed)
}

/// Opens `sealed` and reads the data behind its length, refusing padding
/// that is not zero.
fn open(sealed: &[u8], info: &[u8], secret: &[u8; 32]) -> Result<Vec<u8>, SealError> {
    let (encapsulated, ciphertext) = sealed.split_at(ENCAPSULATED);
    let plaintext =
        envelope::open_with(encapsulated, ciphertext, info, secret).map_err(|_| SealError::Open)?;
    let length = match plaintext.get(..2) {
        Some(&[high, low]) => usize::from(u16::from_be_bytes([high, low])),
        _ => return Err(SealError::Open),
    };
    let data = plaintext.get(2..2 + length).ok_or(SealError::Open)?;
    if plaintext[2 + length..].iter().any(|byte| *byte != 0) {
        return Err(SealError::Open);
    }
    Ok(data.to_vec())
}
