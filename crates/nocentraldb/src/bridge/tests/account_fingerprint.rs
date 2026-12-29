//! The account's own fingerprint through the bridge (NOC-994):
//! `account.fingerprint` answers its digits and words, or `null` while the
//! database waits to be paired, and `account.fingerprintWordsMatch` checks
//! words at their positions against it.

use ncdb_core::cbor::Value;

use super::{Bridge, LOCK, as_text, code, field, map, ok, text};

fn open(pairing: bool) -> Bridge {
    let mut bridge = Bridge::new();
    ok(
        &mut bridge,
        "open",
        map(&[
            ("lock", text(LOCK)),
            ("inMemory", Value::Bool(true)),
            ("pairing", Value::Bool(pairing)),
        ]),
    );
    bridge
}

fn words(fingerprint: &Value) -> Vec<String> {
    match field(fingerprint, "fingerprintWords") {
        Some(Value::Array(words)) => words.iter().map(|w| as_text(w).to_owned()).collect(),
        other => panic!("no words: {other:?}"),
    }
}

fn chosen(pairs: &[(u64, &str)]) -> Value {
    map(&[(
        "words",
        Value::Array(
            pairs
                .iter()
                .map(|(p, w)| map(&[("position", Value::Unsigned(*p)), ("word", text(w))]))
                .collect(),
        ),
    )])
}

#[test]
fn the_fingerprint_answers_digits_and_words_or_null_while_waiting() {
    let mut laptop = open(false);
    let fingerprint = ok(&mut laptop, "account.fingerprint", map(&[]));
    let digits = as_text(field(&fingerprint, "fingerprint").expect("digits"));
    assert_eq!(digits.split(' ').count(), 12);
    assert_eq!(words(&fingerprint).len(), 32);

    let mut phone = open(true);
    assert_eq!(ok(&mut phone, "account.fingerprint", map(&[])), Value::Null);
}

#[test]
fn the_check_answers_whether_the_words_match() {
    let mut laptop = open(false);
    let fingerprint = ok(&mut laptop, "account.fingerprint", map(&[]));
    let words = words(&fingerprint);
    let upper = words[4].to_uppercase();
    let matching = chosen(&[(1, &words[0]), (5, &upper), (9, &words[8])]);
    assert_eq!(
        ok(&mut laptop, "account.fingerprintWordsMatch", matching),
        Value::Bool(true)
    );
    // A word that is not the fifth: a random fingerprint may hold the
    // same word in two places.
    let other = words
        .iter()
        .find(|word| word.to_uppercase() != upper)
        .expect("a fingerprint of 32 words holds more than one");
    let wrong = chosen(&[(1, &words[0]), (5, other), (9, &words[8])]);
    assert_eq!(
        ok(&mut laptop, "account.fingerprintWordsMatch", wrong),
        Value::Bool(false)
    );
}

#[test]
fn words_that_are_not_positions_and_words_are_an_invalid_value() {
    let mut laptop = open(false);
    for args in [
        map(&[]),
        chosen(&[]),
        chosen(&[(1, "a"), (2, "b"), (33, "word")]),
        chosen(&[(1, "a"), (2, "b")]),
        chosen(&[(1, "a"), (2, "b"), (2, "b")]),
        map(&[("words", Value::Array(vec![text("word")]))]),
    ] {
        assert_eq!(
            code(&mut laptop, "account.fingerprintWordsMatch", args),
            "invalidValue"
        );
    }
}
