//! The admission of RFC 0015 ("The admission"): an app's backend signs, with
//! its admission key, that an account's identity may create spaces on one
//! relay until a time, up to a number of spaces.
//!
//! The admission key signs `H("nocentraldb/relay-admission" || canonical
//! map of keys 1 to 4)`, RFC 0003's rule for every signed input. As text,
//! an admission is `ncdb-admit-1:` and the canonical map's bytes in unpadded
//! base64url.
//!
//! Version 2 also limits the identity's stored file bytes, with a key 6
//! that it requires (Carsten, 2026-12-07, NOC-854 and NOC-865). Its key
//! signs `H("nocentraldb/relay-admission-2" || canonical map of every key
//! but 5)`, so a signature of one version never verifies as the other's,
//! and its text starts with `ncdb-admit-2:`. As bytes, the version is the
//! presence of key 6.

use std::fmt;
use std::str::FromStr;

use data_encoding::BASE64URL_NOPAD;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::cbor::{self, Value};
use crate::change::ChangeError;
use crate::membership::fields::{self, Fields};

/// What the text of an admission of version 1 starts with.
pub const PREFIX: &str = "ncdb-admit-1:";

/// What the text of an admission of version 2 starts with.
pub const PREFIX_2: &str = "ncdb-admit-2:";

/// An admission. Everything in it is public, but its `Debug` output leaves
/// out the signature, which says nothing to a reader.
#[derive(Clone, PartialEq, Eq)]
pub struct Admission {
    /// Key 1: the relay it admits to, so it is worth nothing on another.
    /// The RFCs fix no length for a relay id, so the core takes any bytes.
    pub relay_id: Vec<u8>,
    /// Key 2: the identity it admits, the recovery key, or the account key
    /// of an account without one (RFC 0015, "The account's identity").
    pub identity: [u8; 32],
    /// Key 3: when it lapses, in Unix seconds.
    pub until: u64,
    /// Key 4: how many spaces the identity may create on this relay.
    pub spaces: u64,
    /// Key 6, in version 2 only: how many bytes of stored files the
    /// identity's spaces may hold. `None` is version 1, which sets no
    /// limit.
    pub file_bytes: Option<u64>,
    /// Key 5: the admission key's Ed25519 signature over every other key.
    pub signature: [u8; 64],
}

/// Why a text is not an admission. Nothing is read from such a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// It starts with neither `ncdb-admit-1:` nor `ncdb-admit-2:`.
    Prefix,
    /// The rest is not unpadded base64url.
    Encoding,
    /// The bytes are not an admission's canonical map of the version its
    /// prefix names.
    Map,
}

impl Admission {
    /// The context in front of the signed map of version 1.
    pub const CONTEXT: &'static [u8] = b"nocentraldb/relay-admission";

    /// The context in front of the signed map of version 2.
    pub const CONTEXT_2: &'static [u8] = b"nocentraldb/relay-admission-2";

    /// The admission, signed by `admission_key`, that `identity` may create
    /// `spaces` spaces on the relay `relay_id` until `until`.
    pub fn sign(
        admission_key: &SigningKey,
        relay_id: Vec<u8>,
        identity: [u8; 32],
        until: u64,
        spaces: u64,
    ) -> Admission {
        Admission::signed(admission_key, relay_id, identity, until, spaces, None)
    }

    /// The admission of version 2, signed by `admission_key`, that
    /// `identity` may create `spaces` spaces on the relay `relay_id` until
    /// `until`, whose spaces may hold `file_bytes` bytes of stored files.
    pub fn sign_with_file_bytes(
        admission_key: &SigningKey,
        relay_id: Vec<u8>,
        identity: [u8; 32],
        until: u64,
        spaces: u64,
        file_bytes: u64,
    ) -> Admission {
        let file_bytes = Some(file_bytes);
        Admission::signed(admission_key, relay_id, identity, until, spaces, file_bytes)
    }

    fn signed(
        admission_key: &SigningKey,
        relay_id: Vec<u8>,
        identity: [u8; 32],
        until: u64,
        spaces: u64,
        file_bytes: Option<u64>,
    ) -> Admission {
        let mut admission = Admission {
            relay_id,
            identity,
            until,
            spaces,
            file_bytes,
            signature: [0; 64],
        };
        admission.signature = admission_key.sign(&admission.digest()).to_bytes();
        admission
    }

    /// The admission's version: 2 when it carries a file limit, else 1.
    pub fn version(&self) -> u8 {
        if self.file_bytes.is_some() { 2 } else { 1 }
    }

    /// What the admission key signs: the SHA-256 hash of its version's
    /// context and the canonical map of every key but 5.
    pub fn digest(&self) -> [u8; 32] {
        let context = match self.version() {
            1 => Admission::CONTEXT,
            _ => Admission::CONTEXT_2,
        };
        self.digest_under(context)
    }

    /// The hash under version 2's context, whatever the version: what the
    /// key signed when the map is a version 2 without its key 6.
    pub fn digest_as_version_2(&self) -> [u8; 32] {
        self.digest_under(Admission::CONTEXT_2)
    }

    fn digest_under(&self, context: &[u8]) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(context);
        hash.update(cbor::encode(&fields::map(self.unsigned_fields())));
        hash.finalize().into()
    }

    /// Whether the signature verifies, strictly, with `admission_key`.
    /// Whether the relay configures that key, names its own relay id and
    /// has not passed `until` is the relay's to check.
    pub fn verify(&self, admission_key: &[u8; 32]) -> bool {
        verifies(admission_key, &self.digest(), &self.signature)
    }

    /// Whether an admission without a file limit was signed, with
    /// `admission_key`, as version 2: an issuer's version 2 without the key
    /// 6 it requires, which a relay refuses as `malformed` (Carsten,
    /// 2026-12-07, NOC-865). Always false for an admission of version 2.
    pub fn signed_as_version_2(&self, admission_key: &[u8; 32]) -> bool {
        self.file_bytes.is_none()
            && verifies(admission_key, &self.digest_as_version_2(), &self.signature)
    }

    /// The canonical bytes of the admission map.
    pub fn encode(&self) -> Vec<u8> {
        let mut entries = self.unsigned_fields();
        entries.push((5, fields::bytes(&self.signature)));
        cbor::encode(&fields::map(entries))
    }

    /// Decodes canonical bytes of an admission map. Keys 1 to 5 are
    /// required, each of its type and length; key 6, an unsigned integer,
    /// makes it version 2; no other key may appear.
    pub fn decode(bytes: &[u8]) -> Result<Admission, ChangeError> {
        let mut map = Fields::of(cbor::decode(bytes)?)?;
        let admission = Admission {
            relay_id: byte_string(map.required(1)?)?,
            identity: fields::fixed(map.required(2)?)?,
            until: fields::unsigned(map.required(3)?)?,
            spaces: fields::unsigned(map.required(4)?)?,
            signature: fields::fixed(map.required(5)?)?,
            file_bytes: map.optional(6).map(fields::unsigned).transpose()?,
        };
        if let Some(key) = map.0.keys().next() {
            return Err(ChangeError::InvalidValue(*key));
        }
        Ok(admission)
    }

    fn unsigned_fields(&self) -> Vec<(u64, Value)> {
        let mut entries = vec![
            (1, fields::bytes(&self.relay_id)),
            (2, fields::bytes(&self.identity)),
            (3, Value::Unsigned(self.until)),
            (4, Value::Unsigned(self.spaces)),
        ];
        if let Some(file_bytes) = self.file_bytes {
            entries.push((6, Value::Unsigned(file_bytes)));
        }
        entries
    }
}

fn verifies(admission_key: &[u8; 32], digest: &[u8; 32], signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(admission_key) else {
        return false;
    };
    key.verify_strict(digest, &Signature::from_bytes(signature))
        .is_ok()
}

/// Key 1's bytes, of any length.
fn byte_string((key, value): (u64, Value)) -> Result<Vec<u8>, ChangeError> {
    match value {
        Value::Bytes(bytes) => Ok(bytes),
        _ => Err(ChangeError::InvalidValue(key)),
    }
}

/// `ncdb-admit-1:` or `ncdb-admit-2:`, by its version, and unpadded
/// base64url of the canonical map.
impl fmt::Display for Admission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = if self.version() == 1 {
            PREFIX
        } else {
            PREFIX_2
        };
        write!(f, "{prefix}{}", BASE64URL_NOPAD.encode(&self.encode()))
    }
}

/// Reads an admission's text: the prefix, strict unpadded base64url, and
/// the canonical map ([`Admission::decode`]) of the version the prefix
/// names.
impl FromStr for Admission {
    type Err = ReadError;

    fn from_str(text: &str) -> Result<Admission, ReadError> {
        let (version, body) = match (text.strip_prefix(PREFIX), text.strip_prefix(PREFIX_2)) {
            (Some(body), _) => (1, body),
            (_, Some(body)) => (2, body),
            _ => return Err(ReadError::Prefix),
        };
        let bytes = BASE64URL_NOPAD
            .decode(body.as_bytes())
            .map_err(|_| ReadError::Encoding)?;
        let admission = Admission::decode(&bytes).map_err(|_| ReadError::Map)?;
        if admission.version() != version {
            return Err(ReadError::Map);
        }
        Ok(admission)
    }
}

impl fmt::Debug for Admission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Hex<'a>(&'a [u8]);
        impl fmt::Debug for Hex<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                crate::redact::hex(f, self.0)
            }
        }
        f.debug_struct("Admission")
            .field("relay_id", &Hex(&self.relay_id))
            .field("identity", &Hex(&self.identity))
            .field("until", &self.until)
            .field("spaces", &self.spaces)
            .field("file_bytes", &self.file_bytes)
            .finish_non_exhaustive()
    }
}
