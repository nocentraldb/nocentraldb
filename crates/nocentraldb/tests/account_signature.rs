//! `db.account().sign` and `verify_account_signature` (RFC 0009, "Accounts
//! and devices"; RFC 0003, "Account signature"; NOC-862): a device of the
//! account signs an app's bytes under the app's context, and anyone who
//! knows the account's identity verifies it without a database.

mod support;

use nocentraldb::{Db, ErrorCode, OpenOptions, PairKind, PairingAnswer, verify_account_signature};
use support::{LOCK, now};

const CONTEXT: &str = "nexflow.it/agent-login";

fn open(options: OpenOptions) -> Db {
    now(Db::open(options)).unwrap()
}

fn device() -> Db {
    open(OpenOptions::new(LOCK).in_memory())
}

fn pair(device: &Db, new: &Db, kind: PairKind) {
    let invitation = now(new.invitation()).to_string().parse().unwrap();
    let paired = now(device.account().pair(kind, &invitation)).unwrap();
    let answer: PairingAnswer = paired.answer.to_string().parse().unwrap();
    now(new.account().complete_pairing(&answer)).unwrap();
}

#[test]
fn a_signature_verifies_against_the_accounts_identity() {
    let db = device();
    let identity = db.account().identity().unwrap();
    let signature = db.account().sign(CONTEXT, b"challenge 1").unwrap();
    assert_eq!(
        verify_account_signature(&identity, CONTEXT, b"challenge 1", &signature),
        Some(1)
    );
}

#[test]
fn a_signature_fails_under_another_context_other_bytes_or_another_identity() {
    let db = device();
    let identity = db.account().identity().unwrap();
    let signature = db.account().sign(CONTEXT, b"challenge 1").unwrap();
    assert_eq!(
        verify_account_signature(&identity, "nexflow.it/other", b"challenge 1", &signature),
        None
    );
    assert_eq!(
        verify_account_signature(&identity, CONTEXT, b"challenge 2", &signature),
        None
    );
    let other = device().account().identity().unwrap();
    assert_eq!(
        verify_account_signature(&other, CONTEXT, b"challenge 1", &signature),
        None
    );
}

#[test]
fn every_device_of_the_account_signs_for_the_same_identity() {
    let laptop = device();
    let phone = open(OpenOptions::new(LOCK).in_memory().pairing());
    pair(&laptop, &phone, PairKind::Device);
    let identity = laptop.account().identity().unwrap();
    let signature = phone.account().sign(CONTEXT, b"from the phone").unwrap();
    assert_eq!(
        verify_account_signature(&identity, CONTEXT, b"from the phone", &signature),
        Some(1)
    );
}

#[test]
fn a_context_outside_its_limits_is_invalid_value() {
    let db = device();
    for context in ["", "a b", "café", &"a".repeat(65)] {
        let error = db.account().sign(context, b"x").unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidValue, "{context:?}");
    }
    assert!(db.account().sign(&"a".repeat(64), b"x").is_ok());
    assert!(db.account().sign("!~", b"").is_ok());
}

#[test]
fn bytes_above_the_limit_are_invalid_value_and_the_message_holds_none_of_them() {
    let db = device();
    assert!(db.account().sign(CONTEXT, &[7; 65_536]).is_ok());
    let error = db.account().sign(CONTEXT, &[b'z'; 65_537]).unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidValue);
    assert!(error.to_string().contains("65536"), "{error}");
    assert!(!error.to_string().contains("zzz"), "{error}");
}

#[test]
fn a_database_without_the_account_key_is_not_allowed_to_sign() {
    let waiting = open(OpenOptions::new(LOCK).in_memory().pairing());
    // An agent paired into an account holds a certificate, not the key.
    let agent = open(OpenOptions::new(LOCK).in_memory().pairing().agent());
    pair(&device(), &agent, PairKind::Agent);
    let sub_agent = open(OpenOptions::new(LOCK).in_memory().sub_agent());
    for db in [&waiting, &agent, &sub_agent] {
        let error = db.account().sign(CONTEXT, b"x").unwrap_err();
        assert_eq!(error.code(), ErrorCode::NotAllowed);
    }
}

#[test]
fn verification_answers_none_for_input_out_of_form() {
    let db = device();
    let identity = db.account().identity().unwrap();
    let signature = db.account().sign(CONTEXT, b"x").unwrap();
    assert_eq!(
        verify_account_signature("not hex", CONTEXT, b"x", &signature),
        None
    );
    assert_eq!(
        verify_account_signature(&identity[2..], CONTEXT, b"x", &signature),
        None
    );
    assert_eq!(
        verify_account_signature(&identity, CONTEXT, b"x", &[]),
        None
    );
    assert_eq!(
        verify_account_signature(&identity, CONTEXT, b"x", &signature[1..]),
        None
    );
    assert_eq!(
        verify_account_signature(&identity, "", b"x", &signature),
        None
    );
}

#[test]
fn a_signature_never_verifies_as_a_member_certificate() {
    use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind};
    let db = device();
    // Whatever the app signs, the account signature's context string
    // stands in front of it, so the account key's signature is never one
    // over a certificate's digest.
    let bytes = b"a member certificate".to_vec();
    let signature = db.account().sign(CONTEXT, &bytes).unwrap();
    let (head, inner) = signature.split_at(signature.len() - 64);
    assert_eq!(&head[..2], [0xa2, 0x01]);
    assert_eq!(&head[head.len() - 3..], [0x02, 0x58, 0x40]);
    let statement = AccountKeyStatement::decode(&head[2..head.len() - 3]).unwrap();
    let certificate = Certificate {
        account_key: statement.account_key,
        member: ncdb_core::ids::MemberId([9; 32]),
        kind: MemberKind::Device,
        parent: None,
        signature: inner.try_into().unwrap(),
        statement: Some(Box::new(statement.clone())),
    };
    assert!(!certificate.verify(&statement.account_key));
}
