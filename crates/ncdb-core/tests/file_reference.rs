//! The reference of a stored file (RFC 0022, "How a field refers to a
//! stored file"): its canonical CBOR against the vectors
//! docs/rfc/vectors/0022/reference.py writes independently of this crate,
//! and the values a member refuses to read as one.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::file_reference::{DEFAULT_MEDIA_TYPE, FileReference, Refused};
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{FileId, LARGEST};

const VECTORS: &str = include_str!("../../../docs/rfc/vectors/0022/reference.json");

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn array(text: &str) -> [u8; 32] {
    hex(text).try_into().unwrap()
}

/// The vectors of one list of reference.json: `encode` or `read`.
fn vectors(list: &str) -> Vec<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(VECTORS).unwrap()[list]
        .as_array()
        .unwrap()
        .clone()
}

fn reference_of(v: &serde_json::Value) -> FileReference {
    FileReference {
        id: FileId(array(v["fileId"].as_str().unwrap())),
        key: FileKey::from_bytes(array(v["fileKey"].as_str().unwrap())),
        size: v["size"].as_u64().unwrap(),
        media_type: v["mediaType"].as_str().unwrap().to_owned(),
        name: v["name"].as_str().map(str::to_owned),
    }
}

/// A valid reference's map, to change one entry of.
fn map() -> BTreeMap<Key, Value> {
    let mut map = BTreeMap::new();
    map.insert(Key::Unsigned(1), Value::Bytes(vec![1; 32]));
    map.insert(Key::Unsigned(2), Value::Bytes(vec![2; 32]));
    map.insert(Key::Unsigned(3), Value::Unsigned(100));
    map.insert(Key::Unsigned(4), Value::Text("image/jpeg".into()));
    map
}

fn with(key: u64, value: Value) -> Value {
    let mut map = map();
    map.insert(Key::Unsigned(key), value);
    Value::Map(map)
}

fn without(key: u64) -> Value {
    let mut map = map();
    map.remove(&Key::Unsigned(key));
    Value::Map(map)
}

fn refused(value: &Value) -> Refused {
    FileReference::from_value(value).unwrap_err()
}

#[test]
fn a_reference_encodes_as_the_vectors_canonical_cbor() {
    for v in vectors("encode") {
        let reference = reference_of(&v);
        assert_eq!(reference.encode(), hex(v["cbor"].as_str().unwrap()), "{v}");
        assert_eq!(cbor::encode(&reference.to_value()), reference.encode());
    }
}

#[test]
fn a_vectors_cbor_reads_as_its_reference_and_encodes_again_to_the_same_bytes() {
    for v in vectors("encode") {
        let bytes = hex(v["cbor"].as_str().unwrap());
        let read = FileReference::from_value(&cbor::decode(&bytes).unwrap()).unwrap();
        let expected = reference_of(&v);
        assert_eq!(read.id, expected.id);
        assert_eq!(read.size, expected.size);
        assert_eq!(read.media_type, expected.media_type);
        assert_eq!(read.name, expected.name);
        assert_eq!(read.encode(), bytes);
    }
}

#[test]
fn each_read_vector_reads_as_its_outcome() {
    let read = vectors("read");
    assert_eq!(read.len(), 3);
    for v in read {
        let value = cbor::decode(&hex(v["cbor"].as_str().unwrap())).unwrap();
        let outcome = FileReference::from_value(&value);
        match v["outcome"].as_str().unwrap() {
            "reference" => {
                let encodes_to = hex(v["encodesTo"].as_str().unwrap());
                assert_eq!(outcome.unwrap().encode(), encodes_to, "{v}");
            }
            "mustUnderstand" => assert_eq!(outcome.unwrap_err(), Refused::UnknownKey, "{v}"),
            "notAReference" => assert_eq!(outcome.unwrap_err(), Refused::NotAReference, "{v}"),
            other => panic!("unknown outcome {other}"),
        }
    }
}

#[test]
fn a_reference_without_a_name_has_no_key_5() {
    let reference = FileReference {
        id: FileId([1; 32]),
        key: FileKey::from_bytes([2; 32]),
        size: 0,
        media_type: DEFAULT_MEDIA_TYPE.into(),
        name: None,
    };
    let Value::Map(map) = reference.to_value() else {
        panic!("a reference is a map");
    };
    let keys: Vec<_> = map.keys().cloned().collect();
    assert_eq!(keys, (1..=4).map(Key::Unsigned).collect::<Vec<_>>());
    assert_eq!(DEFAULT_MEDIA_TYPE, "application/octet-stream");
}

#[test]
fn a_key_6_to_63_is_one_this_member_must_understand() {
    for key in [6, 7, 63] {
        assert_eq!(
            refused(&with(key, Value::Null)),
            Refused::UnknownKey,
            "{key}"
        );
    }
    // A newer writer may have changed what the known keys mean, so an
    // unknown key weighs more than a known key this member cannot read.
    let mut map = map();
    map.insert(Key::Unsigned(2), Value::Text("not a key".into()));
    map.insert(Key::Unsigned(6), Value::Unsigned(1));
    assert_eq!(refused(&Value::Map(map)), Refused::UnknownKey);
}

#[test]
fn a_key_from_64_up_is_ignored() {
    for key in [64, 1_000, u64::MAX] {
        let read = FileReference::from_value(&with(key, Value::Text("later".into()))).unwrap();
        assert_eq!(read.size, 100, "{key}");
        assert_eq!(read.encode(), cbor::encode(&Value::Map(map())));
    }
}

#[test]
fn a_reference_lacking_a_required_key_is_none() {
    for key in 1..=4 {
        assert_eq!(refused(&without(key)), Refused::NotAReference, "{key}");
    }
    assert!(FileReference::from_value(&without(5)).is_ok());
}

#[test]
fn a_reference_with_a_value_of_the_wrong_form_is_none() {
    let wrong = [
        (1, Value::Bytes(vec![1; 31])),
        (1, Value::Bytes(vec![1; 33])),
        (1, Value::Text("ab".repeat(32))),
        (2, Value::Bytes(vec![2; 31])),
        (2, Value::Bytes(vec![2; 33])),
        (3, Value::Negative(0)),
        (3, Value::Float(1.0)),
        (3, Value::Unsigned(LARGEST + 1)),
        (4, Value::Bytes(b"image/jpeg".to_vec())),
        (5, Value::Null),
        (5, Value::Bytes(b"receipt.pdf".to_vec())),
    ];
    for (key, value) in wrong {
        assert_eq!(
            refused(&with(key, value.clone())),
            Refused::NotAReference,
            "{key}: {value:?}"
        );
    }
}

#[test]
fn a_file_of_1_gib_is_the_largest_a_reference_names() {
    let read = FileReference::from_value(&with(3, Value::Unsigned(LARGEST))).unwrap();
    assert_eq!(read.size, LARGEST);
}

#[test]
fn a_value_that_is_no_map_of_unsigned_keys_is_no_reference() {
    let mut text_key = map();
    text_key.insert(Key::Text("name".into()), Value::Text("receipt.pdf".into()));
    let not = [
        Value::Null,
        Value::Bytes(vec![1; 32]),
        Value::Array(vec![Value::Bytes(vec![1; 32]), Value::Bytes(vec![2; 32])]),
        Value::Map(text_key),
        with(0, Value::Unsigned(0)),
    ];
    for value in not {
        assert_eq!(refused(&value), Refused::NotAReference, "{value:?}");
    }
}

#[test]
fn a_references_debug_output_shows_only_its_id_and_size() {
    let reference = FileReference {
        id: FileId([0xab; 32]),
        key: FileKey::from_bytes([0xcd; 32]),
        size: 7,
        media_type: "text/plain".into(),
        name: Some("passport-scan.pdf".into()),
    };
    let shown = format!("{reference:?}");
    assert!(shown.contains(&"ab".repeat(32)), "{shown}");
    assert!(shown.contains("size: 7"), "{shown}");
    assert!(!shown.contains("cdcd"), "{shown}");
    assert!(!shown.contains("205, 205"), "{shown}");
    assert!(!shown.contains("passport"), "{shown}");
    assert!(!shown.contains("text/plain"), "{shown}");
}
