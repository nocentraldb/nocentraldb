//! Which members of the account space follow a device into its spaces
//! (RFC 0010, "Which spaces a new device joins"; NOC-979).

use ed25519_dalek::SigningKey;
use ncdb_core::ids::MemberId;
use ncdb_core::keys::RecoveryKey;
use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind};

use super::follows;

/// An account key and its statement with `number`, under the recovery key
/// of `code`.
fn account(code: u8, key: u8, number: u64) -> (SigningKey, AccountKeyStatement) {
    let recovery = RecoveryKey::from_code(&[code; 16]);
    let key = SigningKey::from_bytes(&[key; 32]);
    let statement = AccountKeyStatement::sign(&recovery, key.verifying_key().to_bytes(), number);
    (key, statement)
}

fn certificate(
    (key, statement): &(SigningKey, AccountKeyStatement),
    kind: MemberKind,
) -> Certificate {
    Certificate::sign(key, MemberId([0x77; 32]), kind).with_statement(statement.clone())
}

/// What this device holds: the account key of statement 2.
fn held() -> ([u8; 32], AccountKeyStatement) {
    let (key, statement) = account(0x42, 0x12, 2);
    (key.verifying_key().to_bytes(), statement)
}

#[test]
fn a_device_under_the_current_account_key_follows() {
    let (key, statement) = held();
    let current = account(0x42, 0x12, 2);
    assert!(follows(
        &certificate(&current, MemberKind::Device),
        key,
        &statement
    ));
}

#[test]
fn a_device_under_an_older_account_key_of_the_account_follows() {
    let (key, statement) = held();
    let older = account(0x42, 0x11, 1);
    assert!(follows(
        &certificate(&older, MemberKind::Device),
        key,
        &statement
    ));
}

#[test]
fn a_device_of_another_account_does_not_follow() {
    let (key, statement) = held();
    let other = account(0x43, 0x31, 1);
    assert!(!follows(
        &certificate(&other, MemberKind::Device),
        key,
        &statement
    ));
}

#[test]
fn an_agent_does_not_follow() {
    let (key, statement) = held();
    let current = account(0x42, 0x12, 2);
    assert!(!follows(
        &certificate(&current, MemberKind::Agent),
        key,
        &statement
    ));
}

#[test]
fn a_device_under_a_newer_statement_than_this_device_holds_does_not_follow_yet() {
    // This device is behind: it takes the newer account key first, and
    // then certifies the member under it.
    let (key, statement) = held();
    let newer = account(0x42, 0x13, 3);
    assert!(!follows(
        &certificate(&newer, MemberKind::Device),
        key,
        &statement
    ));
}
