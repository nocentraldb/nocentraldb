//! Why a bridge call failed, and the map an answer or event gives for it
//! (RFC 0009, "Errors").

use ncdb_core::cbor::Value;

use super::entries;
use crate::error::{Error, ErrorCode};

/// Why a call failed: RFC 0009's code, a message and the fields the
/// error carries beside them (RFC 0009, "Errors").
pub(crate) struct Failed(pub(super) String, pub(super) String, pub(super) Fields);

/// The fields of an error beside its code and message, each only where
/// the error sets it: for `unknownAccount`, the account's fingerprint as
/// twelve blocks (Carsten, 2026-11-12, NOC-274); for a wrong typed
/// pairing word, its position and the tries left (Carsten, 2026-12-23,
/// NOC-1039); for `pairingExpired`, its reason (NOC-1035).
#[derive(Default)]
pub(crate) struct Fields {
    fingerprint: Option<String>,
    position: Option<u8>,
    tries_left: Option<u8>,
    reason: Option<&'static str>,
}

impl Failed {
    /// A failure with RFC 0009's `code` and `message`, and no other field.
    pub(super) fn new(code: impl Into<String>, message: impl Into<String>) -> Failed {
        Failed(code.into(), message.into(), Fields::default())
    }
}

impl From<Error> for Failed {
    fn from(error: Error) -> Failed {
        let fields = Fields {
            fingerprint: error.fingerprint().map(ToString::to_string),
            position: error.position(),
            tries_left: error.tries_left(),
            reason: error.reason(),
        };
        Failed(code_name(error.code()), error.to_string(), fields)
    }
}

pub(super) fn invalid(message: impl Into<String>) -> Failed {
    Failed::new("invalidValue", message)
}

/// RFC 0009's name of an error code: the variant's name in lower camel
/// case, as `NotFound` is `notFound`.
fn code_name(code: ErrorCode) -> String {
    lower_camel(&format!("{code:?}"))
}

/// A Rust variant's name in lower camel case, as `NotFound` is `notFound`.
pub(super) fn lower_camel(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The map an answer or event gives for `failed`: `code`, `message`, and
/// each field the error sets.
pub(super) fn error_of(failed: &Failed) -> Value {
    let Failed(code, message, fields) = failed;
    let mut error = vec![
        ("code", Value::Text(code.clone())),
        ("message", Value::Text(message.clone())),
    ];
    if let Some(fingerprint) = &fields.fingerprint {
        error.push(("fingerprint", Value::Text(fingerprint.clone())));
    }
    if let Some(position) = fields.position {
        error.push(("position", Value::Unsigned(position.into())));
    }
    if let Some(tries_left) = fields.tries_left {
        error.push(("triesLeft", Value::Unsigned(tries_left.into())));
    }
    if let Some(reason) = fields.reason {
        error.push(("reason", Value::Text(reason.into())));
    }
    entries(error)
}
