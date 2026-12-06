//! The inline file as a basic value (RFC 0004, "Inline files"): its value
//! is a CBOR map of the file's blocks of 65,536 bytes, its size, its media
//! type and an optional name, of at most 256 KiB. A value that breaks that
//! form is kept, outside the field's kind. An unknown "must understand"
//! key, 5 to 63, parks the set; a key from 64 up is ignored. The view folds
//! an inline file's field as a basic value, and parks a stored file's.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

mod examples;

use std::collections::BTreeMap;

use ncdb_core::basic::{BasicValue, INLINE_FILE_BLOCK, INLINE_FILE_LIMIT, Kind};
use ncdb_core::cbor::{Key, Value};
use ncdb_core::field_op::{self, Encoding};
use ncdb_core::log::OperationParkReason;
use ncdb_core::model_lock::ModelLock;
use ncdb_core::view::{Field, Model};

use examples::*;

/// The inline file's map with `blocks`, `size` and `extra` keys.
fn file_with(blocks: Vec<Vec<u8>>, size: u64, extra: &[(u64, Value)]) -> Value {
    let mut map = BTreeMap::new();
    map.insert(
        Key::Unsigned(1),
        Value::Array(blocks.into_iter().map(Value::Bytes).collect()),
    );
    map.insert(Key::Unsigned(2), Value::Unsigned(size));
    map.insert(Key::Unsigned(3), Value::Text("image/webp".into()));
    for (key, value) in extra {
        map.insert(Key::Unsigned(*key), value.clone());
    }
    Value::Map(map)
}

/// A file of `len` bytes, cut into blocks as RFC 0004 says.
fn file(len: usize) -> Value {
    let bytes = vec![7u8; len];
    let blocks = if bytes.is_empty() {
        vec![Vec::new()]
    } else {
        bytes
            .chunks(INLINE_FILE_BLOCK)
            .map(<[u8]>::to_vec)
            .collect()
    };
    file_with(blocks, len as u64, &[])
}

#[test]
fn the_limits_are_256_kib_in_blocks_of_64_kib() {
    assert_eq!(INLINE_FILE_LIMIT, 262_144);
    assert_eq!(INLINE_FILE_BLOCK, 65_536);
}

#[test]
fn allows_a_file_of_any_size_up_to_256_kib() {
    for len in [0, 1, 65_535, 65_536, 65_537, 200_000, 262_144] {
        assert!(Kind::InlineFile.allows(&file(len)), "{len} bytes");
    }
}

#[test]
fn a_name_is_text_and_may_be_left_out() {
    let named = file_with(vec![vec![1, 2]], 2, &[(4, Value::Text("a.webp".into()))]);
    assert!(Kind::InlineFile.allows(&named));
    let not_text = file_with(vec![vec![1, 2]], 2, &[(4, Value::Unsigned(1))]);
    assert!(!Kind::InlineFile.allows(&not_text));
}

#[test]
fn a_value_that_breaks_the_form_is_outside_the_kind() {
    let full = vec![0u8; INLINE_FILE_BLOCK];
    let outside = [
        // Above 256 KiB.
        file(INLINE_FILE_LIMIT + 1),
        // A size that does not add up.
        file_with(vec![vec![1, 2, 3]], 4, &[]),
        // A block other than the last that is shorter than 65,536 bytes.
        file_with(vec![vec![1; 10], vec![2; 10]], 20, &[]),
        // A last block longer than 65,536 bytes.
        file_with(
            vec![vec![1; INLINE_FILE_BLOCK + 1]],
            INLINE_FILE_BLOCK as u64 + 1,
            &[],
        ),
        // An empty block after a full one: an empty file is one empty block only.
        file_with(
            vec![full.clone(), Vec::new()],
            INLINE_FILE_BLOCK as u64,
            &[],
        ),
        // No blocks at all.
        file_with(Vec::new(), 0, &[]),
        // Not a map, and other kinds.
        Value::Bytes(vec![1, 2, 3]),
        Value::Text("a file".into()),
    ];
    for value in outside {
        assert!(!Kind::InlineFile.allows(&value), "{value:?}");
    }
    // A map without its media type.
    let Value::Map(mut map) = file(3) else {
        unreachable!()
    };
    map.remove(&Key::Unsigned(3));
    assert!(!Kind::InlineFile.allows(&Value::Map(map)));
}

#[test]
fn a_may_ignore_key_is_ignored() {
    let value = file_with(vec![vec![1]], 1, &[(64, Value::Bool(true))]);
    assert!(Kind::InlineFile.allows(&value));
}

#[test]
fn a_set_with_an_unknown_must_understand_key_parks_as_an_unknown_argument() {
    let field = BasicValue {
        kind: Kind::InlineFile,
    };
    for (key, parked) in [(5, true), (63, true), (64, false)] {
        let op = write(
            file_with(vec![vec![1]], 1, &[(key, Value::Bool(true))]),
            &[],
        );
        let operation = field_op::encode(&field, &op, T1, "images", "preview");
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
fn the_view_folds_an_inline_file_and_parks_a_stored_one() {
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
        model.collections["images"].get("preview"),
        Some(&Field::Basic(BasicValue {
            kind: Kind::InlineFile
        }))
    );
    assert_eq!(model.collections["images"].get("original"), None);
    assert_eq!(
        model.unregistered["images"].get("original"),
        Some(&("ncdb/file".to_owned(), 1))
    );
}
