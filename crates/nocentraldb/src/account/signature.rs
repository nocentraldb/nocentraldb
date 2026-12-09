//! The account signature (RFC 0003, "Account signature"; RFC 0009,
//! "Accounts and devices"; NOC-862, as the owner chose on NOC-858): a
//! device of the account signs bytes an app chooses, under a context the
//! app names, and anyone who knows the account's identity verifies it with
//! [`verify_account_signature`], without a database.
//!
//! The account key signs the SHA-256 hash of the context string
//! `nocentraldb/account-signature`, the recovery key, the context with its
//! length in one byte in front, and the bytes with their length in eight
//! bytes, big-endian, in front. The signature is the canonical CBOR map of
//! the account key statement that names the signing key (key 1) and the
//! 64-byte Ed25519 signature (key 2). No other input the account key signs
//! starts with this context string, so a signature made here is never
//! valid as a record of RFC 0003, nor under another context.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::membership::AccountKeyStatement;
use sha2::{Digest, Sha256};

use crate::error::{Error, ErrorCode};
use crate::keys;
use crate::pairing::Account;

/// The context string in front of every account signature's input.
const CONTEXT: &[u8] = b"nocentraldb/account-signature";
/// The longest context, in bytes.
const MAX_CONTEXT: usize = 64;
/// The most bytes an account signature signs.
const MAX_BYTES: usize = 65_536;
/// The largest statement number an account signature verifies under,
/// 2^53 - 1, which a TypeScript `number` holds exactly (NOC-868).
const MAX_NUMBER: u64 = (1 << 53) - 1;

impl Account<'_> {
    /// Signs `bytes` with the account key under `context`, such as
    /// `"nexflow.it/agent-login"`, and returns the account signature's
    /// bytes, which [`verify_account_signature`] checks against the
    /// account's [`identity`](Account::identity) (RFC 0009, "Accounts and
    /// devices").
    ///
    /// `context` is 1 to 64 printable ASCII characters other than the
    /// space, and `bytes` at most 65,536 bytes; either outside its limit is
    /// `InvalidValue`, whose message never holds the bytes. Only a device
    /// of the account holds the account key: a database that holds none,
    /// an agent's, a sub-agent's or one waiting to be paired, is
    /// `NotAllowed`.
    pub fn sign(&self, context: &str, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        if !context_holds(context) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::signature_context(MAX_CONTEXT),
            ));
        }
        if bytes.len() > MAX_BYTES {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::signature_bytes_too_large(bytes.len(), MAX_BYTES),
            ));
        }
        let inner = self.db.lock();
        let keys::Account::Holds { key, statement } = &inner.account else {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::SIGN_NEEDS_ACCOUNT_KEY,
            ));
        };
        Ok(signature(key, statement, context, bytes))
    }
}

/// The account signature of `key`, which `statement` names, over `bytes`
/// under `context`, both within their limits.
fn signature(
    key: &SigningKey,
    statement: &AccountKeyStatement,
    context: &str,
    bytes: &[u8],
) -> Vec<u8> {
    let signed = key.sign(&digest(&statement.recovery_key, context, bytes));
    let map = Value::Map(
        [
            (
                Key::Unsigned(1),
                cbor::decode(&statement.encode()).expect("a statement encodes canonically"),
            ),
            (Key::Unsigned(2), Value::Bytes(signed.to_bytes().to_vec())),
        ]
        .into_iter()
        .collect(),
    );
    cbor::encode(&map)
}

/// The number of the account key statement that signed `signature`, when
/// it is an account signature of the account whose identity is
/// `identity`, its recovery key as 64 lowercase hex digits, over `bytes`
/// under `context` (RFC 0003, "Account signature"; RFC 0009, "Accounts and
/// devices"); otherwise `None`. It needs no database and never fails: an
/// identity, a context or bytes outside their form, or a signature that
/// does not read, answer `None`. Both signatures in it are checked
/// strictly, and a statement numbered above 2^53 - 1 does not verify.
///
/// It keeps no state, so it accepts any account key a statement of the
/// identity ever named, one replaced after a device was lost included. The
/// number tells them apart: 1 for the account's first account key, higher
/// for each later one, so an app that keeps the highest number it has seen
/// for an identity refuses a signature with a lower one (NOC-868).
pub fn verify_account_signature(
    identity: &str,
    context: &str,
    bytes: &[u8],
    signature: &[u8],
) -> Option<u64> {
    let identity = identity_of(identity)?;
    if !context_holds(context) || bytes.len() > MAX_BYTES {
        return None;
    }
    let (statement, signed) = parts(signature)?;
    if statement.recovery_key != identity || statement.number > MAX_NUMBER || !statement.verify() {
        return None;
    }
    let key = VerifyingKey::from_bytes(&statement.account_key).ok()?;
    key.verify_strict(
        &digest(&identity, context, bytes),
        &Signature::from_bytes(&signed),
    )
    .ok()
    .map(|()| statement.number)
}

/// The statement and the Ed25519 signature of an account signature's
/// canonical map, which holds exactly keys 1 and 2.
fn parts(signature: &[u8]) -> Option<(AccountKeyStatement, [u8; 64])> {
    let Ok(Value::Map(map)) = cbor::decode(signature) else {
        return None;
    };
    if map.len() != 2 {
        return None;
    }
    let statement = AccountKeyStatement::decode(&cbor::encode(map.get(&Key::Unsigned(1))?)).ok()?;
    let Value::Bytes(signed) = map.get(&Key::Unsigned(2))? else {
        return None;
    };
    Some((statement, signed.as_slice().try_into().ok()?))
}

/// The recovery key that `identity` names: exactly 64 lowercase hex digits.
fn identity_of(identity: &str) -> Option<[u8; 32]> {
    let digits = identity.as_bytes();
    if digits.len() != 64
        || !digits
            .iter()
            .all(|d| matches!(d, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let mut key = [0; 32];
    for (byte, pair) in key.iter_mut().zip(digits.chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(key)
}

/// Whether `context` is 1 to 64 bytes, each from 0x21 to 0x7E.
fn context_holds(context: &str) -> bool {
    (1..=MAX_CONTEXT).contains(&context.len())
        && context.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// What the account key signs: the SHA-256 hash of the context string,
/// the identity, and the context and the bytes, each with its length in
/// front.
fn digest(identity: &[u8; 32], context: &str, bytes: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(CONTEXT);
    hash.update(identity);
    hash.update([context.len() as u8]);
    hash.update(context.as_bytes());
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(bytes);
    hash.finalize().into()
}

#[cfg(test)]
#[path = "signature_tests.rs"]
mod tests;
