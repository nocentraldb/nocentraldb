//! A personal field read through a reference (RFC 0018, "How the view
//! keeps it", a shred): the through column holds the value the target's
//! column holds, so when the keys of the target's space change, an erased
//! value leaves every index it was in, in the same transaction.

mod support;

#[path = "support/member.rs"]
mod member;
#[path = "support/through.rs"]
#[allow(dead_code)]
mod through;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::basic::{BasicValue, Kind, Write};
use ncdb_core::cbor::Value;
use ncdb_core::clock::Hlc;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, OperationId};
use ncdb_core::keys::PersonKey;
use ncdb_core::model_lock::{ModelLock, Person};
use ncdb_core::personal::{self, Place, Sealed};

use member::member;
use through::*;
use view_support::MemDb;

/// The lock with a personal `owner` of each project, and the filings'
/// index `byOwner` on the project's owner.
fn personal_lock() -> ModelLock {
    let mut lock = lock_with(
        r#", "byOwner": { "equal": 1, "fields": [
  { "direction": "asc", "field": "area" },
  { "direction": "asc", "field": "project.owner" }
], "since": 1 }"#,
    );
    let projects = lock.collections.get_mut("projects").unwrap();
    let mut owner = projects.fields["priority"].clone();
    owner.kind = ncdb_core::model_lock::Kind::String;
    owner.personal = Some(Person::Itself);
    projects.fields.insert("owner".into(), owner);
    lock
}

fn key(n: u8) -> PersonKey {
    PersonKey::from_bytes([n; 32])
}

/// The person keys of projects `projects`, each the project itself.
fn keys(projects: &[u8]) -> BTreeMap<[u8; 16], PersonKey> {
    projects.iter().map(|n| ([*n; 16], key(*n))).collect()
}

/// The owner of project `n`, sealed under its person key.
fn owner(n: u8, name: &str) -> ncdb_core::change::Operation {
    let place = Place {
        space: SHARED,
        object: id(n),
        person_key: [n; 16],
        collection: "projects",
        field: "owner",
    };
    let sealed = Sealed {
        person_key: [n; 16],
        bytes: personal::seal(&key(n), &place, &Value::Text(name.into())),
    }
    .to_value();
    let write = Write {
        id: OperationId {
            change: ChangeId([0; 32]),
            position: 0,
        },
        author: member(0),
        stamp: Hlc(u64::from(n)),
        value: sealed,
        replaces: BTreeSet::new(),
    };
    field_op::encode(
        &BasicValue { kind: Kind::Text },
        &write,
        id(n),
        "projects",
        "owner",
    )
}

/// The filings of area 7, by their first id byte, in owner order.
fn by_owner(holder: &Holder) -> Vec<u8> {
    holder
        .view
        .page(FILINGS, "byOwner", &[to(PRIVATE, 7)], None, 10)
        .unwrap()
        .rows
        .iter()
        .map(|(_, object)| object.0[0])
        .collect()
}

#[test]
fn an_erased_value_leaves_the_index_through_the_reference_at_once() {
    let db = MemDb::new();
    let mut holder = Holder::open(&db.0, &personal_lock());
    holder.view.set_person_keys(SHARED, keys(&[1, 2])).unwrap();
    let mut projects = holder.project(1, "active", 1);
    projects.push(owner(1, "zed"));
    projects.extend(holder.project(2, "active", 2));
    projects.push(owner(2, "amy"));
    holder.write(SHARED, projects);
    let mut filings = holder.filing(11, to(SHARED, 1), to(PRIVATE, 7));
    filings.extend(holder.filing(12, to(SHARED, 2), to(PRIVATE, 7)));
    holder.write(PRIVATE, filings);
    assert_eq!(by_owner(&holder), vec![12, 11]);
    // Project 2's owner is erased: an unset value sorts first.
    holder.view.set_person_keys(SHARED, keys(&[1])).unwrap();
    assert_eq!(by_owner(&holder), vec![12, 11]);
    holder.view.set_person_keys(SHARED, keys(&[2])).unwrap();
    assert_eq!(by_owner(&holder), vec![11, 12]);
}
