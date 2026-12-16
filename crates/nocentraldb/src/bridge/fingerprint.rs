//! The bridge's calls for the fingerprint of this database's own account
//! (NOC-994), as the module docs of [`super`] list them.

use ncdb_core::cbor::Value;

use super::{Failed, entries, get, invalid};
use crate::db::Db;

/// `account.fingerprint` `{}`: `{"fingerprint": text, "fingerprintWords":
/// [text; 32]}`, the digits and words of this database's account
/// fingerprint, or `null` while the database waits to be paired.
pub(super) fn fingerprint(db: &Db) -> Value {
    db.account()
        .fingerprint()
        .map_or(Value::Null, |fingerprint| {
            entries([
                ("fingerprint", Value::Text(fingerprint.to_string())),
                ("fingerprintWords", super::words(&fingerprint)),
            ])
        })
}

/// `account.fingerprintWordsMatch` `{"words": [{"position": n, "word":
/// text}]}`: whether every word matches the account fingerprint's word at
/// its position, counted from 1. Words that are not such a list are
/// `invalidValue`; the core refuses fewer than 3 words, a position given
/// twice and a position outside 1 to 32.
pub(super) fn fingerprint_words_match(db: &Db, args: &Value) -> Result<Value, Failed> {
    let shape = || invalid(crate::texts::bridge::FINGERPRINT_WORDS);
    let Some(Value::Array(given)) = get(args, "words") else {
        return Err(shape());
    };
    let mut words = Vec::with_capacity(given.len());
    for entry in given {
        let position = match get(entry, "position") {
            // A position past usize, on wasm32, stays outside 1 to 32.
            Some(Value::Unsigned(n)) => usize::try_from(*n).unwrap_or(usize::MAX),
            _ => return Err(shape()),
        };
        let Some(Value::Text(word)) = get(entry, "word") else {
            return Err(shape());
        };
        words.push((position, word.as_str()));
    }
    Ok(Value::Bool(db.account().fingerprint_words_match(&words)?))
}
