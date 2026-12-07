//! The causal version of objects in the Rust SDK (RFC 0009, "The causal
//! version of objects"; NOC-827): `Space::version(ids)` gives a `Version`
//! whose text is `v1.` and unpadded base64url, and `Space::compare(&a,
//! &b)` answers an `Order`. A version of another space, or a text that is
//! no version, is refused with `InvalidValue`. Concurrent versions are
//! tested between two devices in `sync/tests/causal.rs`.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so these tests run on both targets.
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};

use crate::error::ErrorCode;
use crate::id::ObjectId;
use crate::space::Space;
use crate::value::Value;
use crate::{Db, OpenOptions, Order, Version};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

/// Polls `future`, which must not wait.
fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

/// A database in memory with one space and one task in it.
fn task() -> (Db, Space, ObjectId) {
    let db = now(Db::open(OpenOptions::new(LOCK).in_memory())).unwrap();
    let project = now(db.spaces().create()).unwrap();
    let id = now(project.write(|tx| {
        tx.create("tasks", [("title", Value::from("first"))])?;
        Ok(())
    }))
    .unwrap()
    .ids[0];
    (db, project, id)
}

fn retitle(project: &Space, id: ObjectId, title: &str) {
    now(project.update("tasks", id, [("title", Value::from(title))])).unwrap();
}

/// The text of a version of `project` that names these change ids.
fn naming(project: &Space, changes: &[[u8; 32]]) -> String {
    let mut bytes = HEXLOWER
        .decode(project.id().to_string().as_bytes())
        .unwrap();
    for change in changes {
        bytes.extend_from_slice(change);
    }
    format!("v1.{}", BASE64URL_NOPAD.encode(&bytes))
}

#[test]
fn a_version_reads_back_from_its_text_of_67_characters() {
    let (_db, project, id) = task();
    let version = now(project.version(&[id])).unwrap();
    let text = version.to_string();
    assert!(text.starts_with("v1."));
    assert_eq!(text.len(), 67);
    assert_eq!(text.parse::<Version>().unwrap(), version);
}

#[test]
fn the_same_objects_unchanged_give_an_equal_version() {
    let (_db, project, id) = task();
    let one = now(project.version(&[id])).unwrap();
    let two = now(project.version(&[id])).unwrap();
    assert_eq!(one, two);
    assert_eq!(now(project.compare(&one, &two)).unwrap(), Order::Equal);
}

#[test]
fn a_version_before_a_change_of_the_object_comes_before_the_one_after_it() {
    let (_db, project, id) = task();
    let old = now(project.version(&[id])).unwrap();
    retitle(&project, id, "second");
    let new = now(project.version(&[id])).unwrap();
    assert_eq!(now(project.compare(&old, &new)).unwrap(), Order::Before);
    assert_eq!(now(project.compare(&new, &old)).unwrap(), Order::After);
}

#[test]
fn a_change_of_another_object_leaves_the_version_equal() {
    let (_db, project, id) = task();
    let old = now(project.version(&[id])).unwrap();
    now(project.write(|tx| {
        tx.create("tasks", [("title", Value::from("other"))])?;
        Ok(())
    }))
    .unwrap();
    let new = now(project.version(&[id])).unwrap();
    assert_eq!(now(project.compare(&old, &new)).unwrap(), Order::Equal);
}

#[test]
fn an_id_with_no_change_gives_the_empty_version_which_comes_first() {
    let (_db, project, id) = task();
    let unknown: ObjectId = "77".repeat(16).parse().unwrap();
    let empty = now(project.version(&[unknown])).unwrap();
    assert_eq!(empty.to_string().len(), 25);
    assert_eq!(
        now(project.version(&[id, unknown])).unwrap(),
        now(project.version(&[id])).unwrap()
    );
    let some = now(project.version(&[id])).unwrap();
    assert_eq!(now(project.compare(&empty, &some)).unwrap(), Order::Before);
}

#[test]
fn a_version_naming_a_change_this_copy_does_not_hold_compares_unknown() {
    let (_db, project, id) = task();
    let mine = now(project.version(&[id])).unwrap();
    let ahead: Version = naming(&project, &[[0xee; 32]]).parse().unwrap();
    assert_eq!(now(project.compare(&mine, &ahead)).unwrap(), Order::Unknown);
}

#[test]
fn a_version_of_another_space_is_refused_with_invalid_value() {
    let (db, project, id) = task();
    let other = now(db.spaces().create()).unwrap();
    let theirs = now(other.version(&[id])).unwrap();
    let mine = now(project.version(&[id])).unwrap();
    let refused = now(project.compare(&mine, &theirs)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
}

#[test]
fn a_text_that_is_no_version_is_refused_with_invalid_value() {
    let (_db, project, _) = task();
    let good = naming(&project, &[[3; 32]]);
    for text in [
        String::new(),
        good.replacen("v1.", "v2.", 1),
        format!("{good}="),
        good[..good.len() - 1].to_owned(),
        naming(&project, &[[9; 32], [3; 32]]),
        naming(&project, &[[3; 32], [3; 32]]),
    ] {
        let refused = text.parse::<Version>().unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{text:?}");
    }
}
