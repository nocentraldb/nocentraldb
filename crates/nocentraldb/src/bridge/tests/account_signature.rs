//! `account.sign` through the bridge (RFC 0009, "Accounts and devices";
//! NOC-862): `{"context": text, "bytes": bytes}` answers the account
//! signature's bytes, which `verify_account_signature` checks against the
//! identity `open` answered.

use ncdb_core::cbor::Value;

use super::{Bridge, LOCK, as_text, code, field, map, ok, text};
use crate::verify_account_signature;

#[test]
fn account_sign_answers_a_signature_of_the_accounts_identity() {
    let mut bridge = Bridge::new();
    let opened = ok(
        &mut bridge,
        "open",
        map(&[("lock", text(LOCK)), ("inMemory", Value::Bool(true))]),
    );
    let identity = as_text(field(&opened, "identity").unwrap()).to_owned();
    let args = map(&[
        ("context", text("nexflow.it/agent-login")),
        ("bytes", Value::Bytes(b"challenge".to_vec())),
    ]);
    let Value::Bytes(signature) = ok(&mut bridge, "account.sign", args) else {
        panic!("the signature's bytes");
    };
    assert_eq!(
        verify_account_signature(
            &identity,
            "nexflow.it/agent-login",
            b"challenge",
            &signature
        ),
        Some(1)
    );
}

#[test]
fn account_sign_refuses_arguments_out_of_form() {
    let mut bridge = super::opened();
    let bytes = Value::Bytes(b"x".to_vec());
    let no_context = map(&[("bytes", bytes.clone())]);
    assert_eq!(
        code(&mut bridge, "account.sign", no_context),
        "invalidValue"
    );
    let text_bytes = map(&[("context", text("a")), ("bytes", text("x"))]);
    assert_eq!(
        code(&mut bridge, "account.sign", text_bytes),
        "invalidValue"
    );
    let spaced = map(&[("context", text("a b")), ("bytes", bytes)]);
    assert_eq!(code(&mut bridge, "account.sign", spaced), "invalidValue");
}
