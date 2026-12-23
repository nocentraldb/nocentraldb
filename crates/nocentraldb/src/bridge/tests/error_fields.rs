//! The fields a pairing error answers beside its code (Carsten,
//! 2026-12-23, NOC-1039 and NOC-1035): `position` and `triesLeft` for a
//! wrong typed word, and `reason` for `pairingExpired`.

use super::*;
use crate::error::{Error, ErrorCode};

#[test]
fn a_wrong_word_answers_its_position_and_the_tries_left() {
    let error = Error::new(ErrorCode::InvalidValue, "the first word").with_wrong_word(1, 2);
    let answer = super::super::failure_of(4, &error.into());
    let error = field(&answer, "error").expect("an error");
    assert_eq!(field(error, "code"), Some(&text("invalidValue")));
    assert_eq!(field(error, "position"), Some(&Value::Unsigned(1)));
    assert_eq!(field(error, "triesLeft"), Some(&Value::Unsigned(2)));
}

#[test]
fn an_error_without_the_fields_answers_none_of_them() {
    let error = Error::new(ErrorCode::InvalidValue, "another value");
    let answer = super::super::failure_of(5, &error.into());
    let error = field(&answer, "error").expect("an error");
    for name in ["position", "triesLeft", "fingerprint", "reason"] {
        assert_eq!(field(error, name), None, "{name}");
    }
}

#[test]
fn a_pairing_expired_answers_its_reason() {
    for reason in [
        crate::mailbox::Closed::Lapsed,
        crate::mailbox::Closed::Withdrawn,
        crate::mailbox::Closed::Answered,
        crate::mailbox::Closed::NotWaiting,
    ] {
        let error = reason.error();
        let name = error.reason().expect("set");
        let answer = super::super::failure_of(6, &error.into());
        let error = field(&answer, "error").expect("an error");
        assert_eq!(field(error, "code"), Some(&text("pairingExpired")));
        assert_eq!(field(error, "reason"), Some(&text(name)));
    }
}
