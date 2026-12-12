//! The account signature is the vectors' signature byte for byte: Ed25519
//! is deterministic, so the account key of the vectors (seed 0x11 * 32),
//! under their statement, signs case `valid` exactly as generate.py did.

use ed25519_dalek::SigningKey;
use ncdb_core::membership::AccountKeyStatement;
use sha2::{Digest, Sha256};

const CASES: &str = include_str!("../../../../docs/rfc/vectors/account-signature/cases.txt");
const SIGNED_INPUT: &str =
    include_str!("../../../../docs/rfc/vectors/account-signature/signed-input.hex");

fn hex(text: &str) -> Vec<u8> {
    let text = text.trim();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn field(name: &str) -> Vec<u8> {
    let block = CASES.split("\n\n").next().unwrap();
    assert!(block.starts_with("case valid\n"));
    let value = block
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name} ")))
        .unwrap();
    if name == "context" {
        value.as_bytes().to_vec()
    } else {
        hex(value)
    }
}

#[test]
fn the_digest_is_the_hash_of_the_vectors_signed_input() {
    let identity: [u8; 32] = field("identity").try_into().unwrap();
    let context = String::from_utf8(field("context")).unwrap();
    let expected: [u8; 32] = Sha256::digest(hex(SIGNED_INPUT)).into();
    assert_eq!(
        super::digest(&identity, &context, &field("bytes")),
        expected
    );
}

#[test]
fn the_account_key_of_the_vectors_signs_case_valid_byte_for_byte() {
    let vector = field("signature");
    let statement = AccountKeyStatement::decode(&vector[2..vector.len() - 67]).unwrap();
    let key = SigningKey::from_bytes(&[0x11; 32]);
    let context = String::from_utf8(field("context")).unwrap();
    assert_eq!(
        super::signature(&key, &statement, &context, &field("bytes")),
        vector
    );
}
