//! The mailbox record of RFC 0019 ("The mailbox key"): the public half of an
//! account's mailbox key, signed by the account key, with the account key
//! statement that names that key. A device of the account publishes it at
//! the relay when it starts to follow the account's pairing mailbox. A new
//! device checks it before it seals a pairing request to the key, and so
//! does the relay before it keeps it.
//!
//! The account key signs `H("nocentraldb/pairing-mailbox" || canonical map
//! of keys 1 and 2)`, following RFC 0003's rule for every signed input. An
//! Ed25519 signature is deterministic, so every device of the account
//! publishes the same bytes for the same account key.
//!
//! This module holds the record only. The mailbox key's derivation from the
//! account key and the two seals of a request and an answer are not built
//! here.

use std::fmt;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::cbor::{self, Value};
use crate::change::ChangeError;
use crate::membership::AccountKeyStatement;
use crate::membership::fields::{self, Fields};
use crate::redact;

/// The length of a sealed pairing request (RFC 0019, "The request and the
/// answer"): HPKE's encapsulated key, 32 bytes, and the ciphertext with its
/// tag of a plaintext padded to 269 bytes.
pub const SEALED_REQUEST: usize = 317;

/// The length of a sealed pairing answer: HPKE's encapsulated key, 32
/// bytes, and the ciphertext with its tag of a plaintext padded to 350
/// bytes.
pub const SEALED_ANSWER: usize = 398;

/// A mailbox record. Its keys are public, so its `Debug` output shows the
/// mailbox key as hex.
#[derive(Clone, PartialEq, Eq)]
pub struct MailboxRecord {
    /// Key 1: the account key statement that names the account key and its
    /// number.
    pub statement: AccountKeyStatement,
    /// Key 2: the mailbox key's X25519 public key.
    pub mailbox_key: [u8; 32],
    /// Key 3: the account key's Ed25519 signature over keys 1 and 2.
    pub signature: [u8; 64],
}

impl MailboxRecord {
    /// The context in front of the signed map.
    pub const CONTEXT: &'static [u8] = b"nocentraldb/pairing-mailbox";

    /// The record of `mailbox_key`, signed by `account`, the key that
    /// `statement` names.
    pub fn sign(
        account: &SigningKey,
        statement: AccountKeyStatement,
        mailbox_key: [u8; 32],
    ) -> MailboxRecord {
        let mut record = MailboxRecord {
            statement,
            mailbox_key,
            signature: [0; 64],
        };
        record.signature = account.sign(&record.digest()).to_bytes();
        record
    }

    /// What the account key signs: the SHA-256 hash of the context and the
    /// canonical map of keys 1 and 2.
    pub fn digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(MailboxRecord::CONTEXT);
        hash.update(cbor::encode(&fields::map(self.unsigned_fields())));
        hash.finalize().into()
    }

    /// Whether the record holds for the account `identity`: its statement
    /// names that recovery key and verifies under it, and the account key
    /// the statement names signed the record, checked strictly.
    pub fn verify(&self, identity: &[u8; 32]) -> bool {
        if self.statement.recovery_key != *identity || !self.statement.verify() {
            return false;
        }
        let Ok(key) = VerifyingKey::from_bytes(&self.statement.account_key) else {
            return false;
        };
        key.verify_strict(&self.digest(), &Signature::from_bytes(&self.signature))
            .is_ok()
    }

    /// The canonical bytes of the record map.
    pub fn encode(&self) -> Vec<u8> {
        let mut entries = self.unsigned_fields();
        entries.push((3, fields::bytes(&self.signature)));
        cbor::encode(&fields::map(entries))
    }

    /// Decodes canonical bytes of a record map. All three keys are
    /// required, and no other key may appear.
    pub fn decode(bytes: &[u8]) -> Result<MailboxRecord, ChangeError> {
        let mut map = Fields::of(cbor::decode(bytes)?)?;
        let statement = AccountKeyStatement::from_value(map.required(1)?.1)
            .map_err(|_| ChangeError::InvalidValue(1))?;
        let mailbox_key = fields::fixed(map.required(2)?)?;
        let signature = fields::fixed(map.required(3)?)?;
        if let Some(key) = map.0.keys().next() {
            return Err(ChangeError::InvalidValue(*key));
        }
        Ok(MailboxRecord {
            statement,
            mailbox_key,
            signature,
        })
    }

    fn unsigned_fields(&self) -> Vec<(u64, Value)> {
        vec![
            (1, self.statement.to_value()),
            (2, fields::bytes(&self.mailbox_key)),
        ]
    }
}

impl fmt::Debug for MailboxRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        struct Hex<'a>(&'a [u8]);
        impl fmt::Debug for Hex<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                redact::hex(f, self.0)
            }
        }
        f.debug_struct("MailboxRecord")
            .field("statement", &self.statement)
            .field("mailbox_key", &Hex(&self.mailbox_key))
            .finish_non_exhaustive()
    }
}
