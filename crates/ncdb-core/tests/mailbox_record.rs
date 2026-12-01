//! RFC 0019, "The mailbox key": the mailbox record, the mailbox key's
//! public half signed by the account key, with the account key statement
//! that names that key. The account key signs
//! `H("nocentraldb/pairing-mailbox" || canonical map of keys 1 and 2)`, and
//! a reader checks the statement against the identity, then the signature
//! against the account key the statement names.

use ed25519_dalek::SigningKey;
use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::keys::RecoveryKey;
use ncdb_core::mailbox::{self, MailboxRecord};
use ncdb_core::membership::AccountKeyStatement;
use sha2::{Digest, Sha256};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

fn recovery() -> RecoveryKey {
    RecoveryKey::from_code(&[0x19; 16])
}

fn account() -> SigningKey {
    SigningKey::from_bytes(&[0x2A; 32])
}

fn statement(number: u64) -> AccountKeyStatement {
    AccountKeyStatement::sign(&recovery(), account().verifying_key().to_bytes(), number)
}

fn record() -> MailboxRecord {
    signed(&account(), statement(1), [0x77; 32])
}

#[test]
fn a_signed_record_verifies_under_its_identity() {
    assert!(record().verify(&recovery().public()));
}

#[test]
fn a_record_verifies_under_no_other_identity() {
    let other = RecoveryKey::from_code(&[0x20; 16]).public();
    assert!(!record().verify(&other));
}

#[test]
fn the_account_key_signs_the_context_and_the_map_of_keys_1_and_2() {
    let record = record();
    let map = Value::Map(
        [
            (
                Key::Unsigned(1),
                cbor::decode(&statement(1).encode()).unwrap(),
            ),
            (Key::Unsigned(2), Value::Bytes(vec![0x77; 32])),
        ]
        .into_iter()
        .collect(),
    );
    let mut hash = Sha256::new();
    hash.update(b"nocentraldb/pairing-mailbox");
    hash.update(cbor::encode(&map));
    let digest: [u8; 32] = hash.finalize().into();
    assert_eq!(record.digest(), digest);
    let key = account().verifying_key();
    let signature = ed25519_dalek::Signature::from_bytes(&record.signature);
    assert!(key.verify_strict(&digest, &signature).is_ok());
}

#[test]
fn a_record_signed_by_another_key_does_not_verify() {
    let other = SigningKey::from_bytes(&[0x2B; 32]);
    let forged = signed(&other, statement(1), [0x77; 32]);
    assert!(!forged.verify(&recovery().public()));
}

#[test]
fn a_changed_mailbox_key_does_not_verify() {
    let mut record = record();
    record.mailbox_key = [0x78; 32];
    assert!(!record.verify(&recovery().public()));
}

#[test]
fn a_statement_that_does_not_verify_fails_the_record() {
    let mut broken = statement(1);
    broken.number = 2;
    let record = signed(&account(), broken, [0x77; 32]);
    assert!(!record.verify(&recovery().public()));
}

#[test]
fn a_record_round_trips_through_its_canonical_map() {
    let record = record();
    let bytes = record.encode();
    assert_eq!(MailboxRecord::decode(&bytes).unwrap(), record);
    let Value::Map(map) = cbor::decode(&bytes).unwrap() else {
        panic!("a map");
    };
    let keys: Vec<_> = map.keys().cloned().collect();
    assert_eq!(keys, [Key::Unsigned(1), Key::Unsigned(2), Key::Unsigned(3)]);
}

#[test]
fn a_record_with_another_key_or_a_wrong_length_is_refused() {
    let Value::Map(mut map) = cbor::decode(&record().encode()).unwrap() else {
        panic!("a map");
    };
    let mut extra = map.clone();
    extra.insert(Key::Unsigned(4), Value::Unsigned(0));
    assert!(MailboxRecord::decode(&cbor::encode(&Value::Map(extra))).is_err());
    map.insert(Key::Unsigned(2), Value::Bytes(vec![0x77; 31]));
    assert!(MailboxRecord::decode(&cbor::encode(&Value::Map(map))).is_err());
    assert!(MailboxRecord::decode(&[0xA0]).is_err());
}

#[test]
fn the_sealed_sizes_are_fixed() {
    assert_eq!(mailbox::SEALED_REQUEST, 317);
    assert_eq!(mailbox::SEALED_ANSWER, 398);
}

/// Signs a mailbox record as a device of the account does: the account
/// key signs the record's digest.
pub fn signed(
    account: &SigningKey,
    statement: AccountKeyStatement,
    mailbox_key: [u8; 32],
) -> MailboxRecord {
    let mut record = MailboxRecord {
        statement,
        mailbox_key,
        signature: [0; 64],
    };
    record.signature = ed25519_dalek::Signer::sign(account, &record.digest()).to_bytes();
    record
}
