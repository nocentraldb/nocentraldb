//! `ncdb/file` in `model.lock.json` (RFC 0005, "Field types"; RFC 0022,
//! "Two building blocks"): `nc.file({ inline: true })` locks as the type
//! `ncdb/file` with the key `inline: true`. It is a basic value, so it can
//! be personal, but no index can use it in v1, and `inline` is fixed once
//! the field is added.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::model_lock::{Kind, ModelLock, Refusal, check};

/// Images with an inline preview, and people with a personal photo.
const LOCK: &str = r#"{
  "collections": {
    "images": {
      "fields": {
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },
        "title": { "rule": 1, "since": 1, "type": "ncdb/string" }
      },
      "since": 1
    },
    "people": {
      "fields": {
        "photo": { "inline": true, "personal": { "person": "self" }, "rule": 1, "since": 1, "type": "ncdb/file" }
      },
      "since": 1
    }
  },
  "format": 1,
  "model": { "hash": "sha256:00", "id": "000102030405060708090a0b0c0d0e0f", "version": 1 },
  "plugins": {}
}"#;

fn lock() -> ModelLock {
    ModelLock::from_json(LOCK).expect("the lock reads")
}

/// The lock at `version` with `images.preview` written as `entry`.
fn preview_as(version: u64, entry: &str) -> ModelLock {
    let text = LOCK.replace(
        r#""preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
        &format!(r#""preview": {entry}"#),
    );
    let mut lock = ModelLock::from_json(&text).unwrap();
    lock.model.version = version;
    lock.model.hash = lock.compute_hash();
    lock
}

#[test]
fn reads_an_inline_file_field() {
    let preview = lock().field("images", "preview").unwrap().clone();
    assert_eq!(preview.kind, Kind::File { inline: true });
    assert_eq!(preview.kind.type_id(), "ncdb/file");
}

#[test]
fn reads_a_file_field_without_inline_as_a_stored_file() {
    let lock = preview_as(1, r#"{ "rule": 1, "since": 1, "type": "ncdb/file" }"#);
    assert_eq!(
        lock.field("images", "preview").unwrap().kind,
        Kind::File { inline: false }
    );
}

#[test]
fn writes_it_back_as_it_was_read() {
    assert_eq!(
        lock().to_json(),
        serde_json::from_str::<serde_json::Value>(LOCK).unwrap()
    );
}

#[test]
fn an_inline_file_is_a_basic_value_that_can_be_personal() {
    assert!(Kind::File { inline: true }.is_basic());
    assert_eq!(check::validate(&lock()), vec![]);
}

#[test]
fn no_index_can_use_a_file_field() {
    assert!(!Kind::File { inline: true }.is_indexable());
    let text = LOCK.replace(
        r#""since": 1
    },
    "people""#,
        r#""indexes": { "byPreview": { "equal": 0, "fields": [{ "direction": "asc", "field": "preview" }], "since": 1 } },
      "since": 1
    },
    "people""#,
    );
    let refusals = check::validate(&ModelLock::from_json(&text).unwrap());
    assert!(
        refusals.iter().any(|r| matches!(
            r,
            Refusal::IndexNotIndexable { field, type_id, .. } if field == "preview" && type_id == "ncdb/file"
        )),
        "{refusals:?}"
    );
}

#[test]
fn inline_is_fixed_once_the_field_is_added() {
    let inline = preview_as(
        1,
        r#"{ "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
    );
    let stored = preview_as(2, r#"{ "rule": 1, "since": 1, "type": "ncdb/file" }"#);
    for (before, after) in [(&inline, &stored), (&stored, &inline)] {
        let refusals = check::successor(before, after);
        assert!(
            refusals
                .iter()
                .any(|r| matches!(r, Refusal::TypeChanged { field, .. } if field == "preview")),
            "{refusals:?}"
        );
    }
}

#[test]
fn a_text_field_cannot_become_a_file() {
    let text = preview_as(1, r#"{ "rule": 1, "since": 1, "type": "ncdb/string" }"#);
    let file = preview_as(
        2,
        r#"{ "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
    );
    assert!(!check::successor(&text, &file).is_empty());
}

#[test]
fn the_model_hash_tells_an_inline_file_from_a_stored_one() {
    let inline = preview_as(
        1,
        r#"{ "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
    );
    let stored = preview_as(1, r#"{ "rule": 1, "since": 1, "type": "ncdb/file" }"#);
    assert_ne!(inline.model.hash, stored.model.hash);
}

#[test]
fn inline_is_true_or_left_out() {
    let text = LOCK.replacen(r#""inline": true"#, r#""inline": false"#, 1);
    let error = ModelLock::from_json(&text).unwrap_err();
    assert_eq!(error.path, "collections.images.fields.preview.inline");
}
