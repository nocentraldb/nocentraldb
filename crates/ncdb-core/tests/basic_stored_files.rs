//! The stored file's field as a basic value (RFC 0022, "How a field refers
//! to a stored file"; RFC 0004, "Stored files"): its value is the
//! reference, a CBOR map of the file id, the file key, the size, the media
//! type and an optional name (key 5). The lock's `ncdb/file` without
//! `inline` gives the view this kind, not the inline file's: an unknown
//! "must understand" key, 6 to 63, parks the set as an unknown argument,
//! while key 5 is the reference's name, and a key from 64 up is ignored.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

mod examples;

use std::collections::BTreeMap;

use ncdb_core::basic::{BasicValue, Kind};
use ncdb_core::cbor::{Key, Value};
use ncdb_core::field_op::{self, Encoding};
use ncdb_core::log::OperationParkReason;
use ncdb_core::model_lock::ModelLock;
use ncdb_core::view::{Field, Model};

use examples::*;

/// A reference's map with `extra` keys.
fn reference_with(extra: &[(u64, Value)]) -> Value {
    let mut map = BTreeMap::new();
    map.insert(Key::Unsigned(1), Value::Bytes(vec![1; 32]));
    map.insert(Key::Unsigned(2), Value::Bytes(vec![2; 32]));
    map.insert(Key::Unsigned(3), Value::Unsigned(100));
    map.insert(Key::Unsigned(4), Value::Text("image/jpeg".into()));
    for (key, value) in extra {
        map.insert(Key::Unsigned(*key), value.clone());
    }
    Value::Map(map)
}

fn stored_file() -> BasicValue {
    BasicValue {
        kind: Kind::StoredFile,
    }
}

#[test]
fn a_reference_is_a_value_of_a_stored_files_field() {
    assert!(Kind::StoredFile.allows(&reference_with(&[])));
    let named = reference_with(&[(5, Value::Text("receipt.pdf".into()))]);
    assert!(Kind::StoredFile.allows(&named));
    assert!(Kind::StoredFile.allows(&reference_with(&[(64, Value::Bool(true))])));
}

#[test]
fn a_value_that_is_no_reference_is_not_one_of_a_stored_files_field() {
    for value in [
        Value::Text("receipt.pdf".into()),
        Value::Bytes(vec![1; 32]),
        reference_with(&[(1, Value::Bytes(vec![1; 31]))]),
        reference_with(&[(5, Value::Unsigned(5))]),
        reference_with(&[(6, Value::Bool(true))]),
        // An inline file's map is no reference.
        Value::Map(
            [
                (Key::Unsigned(1), Value::Array(vec![Value::Bytes(vec![1])])),
                (Key::Unsigned(2), Value::Unsigned(1)),
                (Key::Unsigned(3), Value::Text("image/webp".into())),
            ]
            .into(),
        ),
    ] {
        assert!(!Kind::StoredFile.allows(&value), "{value:?}");
    }
}

#[test]
fn a_set_with_an_unknown_must_understand_key_parks_as_an_unknown_argument() {
    let field = stored_file();
    for (key, parked) in [(6, true), (63, true), (5, false), (64, false)] {
        let value = match key {
            5 => Value::Text("receipt.pdf".into()),
            _ => Value::Bool(true),
        };
        let op = write(reference_with(&[(key, value)]), &[]);
        let operation = field_op::encode(&field, &op, T1, "images", "original");
        let decoded = field.decode(&operation, origin());
        if parked {
            assert_eq!(
                decoded,
                Err(OperationParkReason::UnknownArgument),
                "key {key}"
            );
        } else {
            assert_eq!(decoded.as_ref(), Ok(&op), "key {key}");
        }
    }
}

#[test]
fn a_set_that_clears_the_field_or_holds_no_reference_does_not_park() {
    let field = stored_file();
    for value in [Value::Null, Value::Text("not a reference".into())] {
        let op = write(value, &[]);
        let operation = field_op::encode(&field, &op, T1, "images", "original");
        assert_eq!(field.decode(&operation, origin()).as_ref(), Ok(&op));
    }
}

#[test]
fn the_view_folds_a_stored_files_field_as_a_stored_file() {
    let lock = ModelLock::from_json(
        r#"{
  "collections": {
    "images": {
      "fields": {
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" }
      },
      "since": 1
    }
  },
  "format": 1,
  "model": { "hash": "sha256:00", "id": "000102030405060708090a0b0c0d0e0f", "version": 1 },
  "plugins": {}
}"#,
    )
    .unwrap();
    let model = Model::from_lock(&lock).unwrap();
    assert_eq!(
        model.collections["images"].get("original"),
        Some(&Field::Basic(stored_file()))
    );
    assert_eq!(
        model.collections["images"].get("preview"),
        Some(&Field::Basic(BasicValue {
            kind: Kind::InlineFile
        }))
    );
    assert!(!model.unregistered("images", "original"));
}
