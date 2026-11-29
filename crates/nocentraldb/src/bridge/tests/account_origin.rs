//! How the database came to its account, through the bridge (RFC 0009,
//! "Accounts and devices"; Carsten, 2026-11-29, NOC-586): `open` answers
//! `"origin"`, `"created"` or `"recovered"`, or `null` while the database
//! waits to be paired, and `account.completePairing` answers `"paired"`.

use ncdb_core::cbor::Value;

use super::{Bridge, LOCK, field, map, ok, text};

fn open(extra: &[(&str, Value)]) -> (Bridge, Value) {
    let mut bridge = Bridge::new();
    let mut args = vec![("lock", text(LOCK)), ("inMemory", Value::Bool(true))];
    args.extend(extra.iter().cloned());
    let answer = ok(&mut bridge, "open", map(&args));
    (bridge, answer)
}

#[test]
fn open_answers_created_and_completing_a_pairing_answers_paired() {
    let (mut laptop, opened) = open(&[]);
    assert_eq!(field(&opened, "origin"), Some(&text("created")));

    let (mut phone, waiting) = open(&[("pairing", Value::Bool(true))]);
    assert_eq!(field(&waiting, "origin"), Some(&Value::Null));

    let invitation = field(&ok(&mut phone, "invitation", map(&[])), "text")
        .expect("a text")
        .clone();
    let paired = ok(
        &mut laptop,
        "account.pair",
        map(&[("kind", text("device")), ("invitation", invitation)]),
    );
    let answer = field(&paired, "answer").expect("an answer").clone();
    let completed = ok(
        &mut phone,
        "account.completePairing",
        map(&[("answer", answer)]),
    );
    assert_eq!(field(&completed, "origin"), Some(&text("paired")));
}

#[test]
fn open_with_a_recovery_code_answers_recovered() {
    let (mut laptop, _) = open(&[]);
    let code = ok(&mut laptop, "account.recoveryCode", map(&[]));
    let Some(Value::Array(words)) = field(&code, "words") else {
        panic!("a new account has its code");
    };
    let words: Vec<&str> = words
        .iter()
        .map(|word| match word {
            Value::Text(word) => word.as_str(),
            _ => panic!("a word is text"),
        })
        .collect();

    let (_, recovered) = open(&[("recover", text(&words.join(" ")))]);
    assert_eq!(field(&recovered, "origin"), Some(&text("recovered")));
}
