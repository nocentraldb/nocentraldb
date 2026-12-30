//! Two handles on one database file and the person keys (NOC-1080): a
//! handle learns the person keys another handle drew in a space it holds
//! already, from the records the file keeps, and opens personal fields
//! with them; it drops a key the other handle's shred erased; and reading
//! a space the other handle created takes no write lock.

use std::time::{Duration, Instant};

use super::provisional::erase_key;
use super::support::*;
use crate::db::Db;
use crate::keys::{Keys, Secrets};
use crate::space::Space;
use crate::value::Value;
use crate::{ObjectId, OpenOptions};

/// A handle of the database in `dir`, on the personal test model, without
/// a relay. Every handle of `dir` is the same member.
fn open_at(dir: &TempDir) -> Db {
    let key_file = dir.0.join("member.key");
    if !key_file.exists() {
        let keys = Keys::of_account(Secrets::new([1; 32], [0x81; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = OpenOptions::new(&crate::personal_write_tests::lock())
        .path(dir.0.join("data"))
        .key_file(key_file);
    now(Db::open(options)).expect("the personal lock opens")
}

/// The name of the project `id` as `space` reads it.
fn name(space: &Space, id: ObjectId) -> Option<String> {
    let object = now(space.get("projects", id)).unwrap()?;
    object.get::<&str>("name").unwrap().map(str::to_owned)
}

/// The space `space` as the handle `db` holds it.
fn held(db: &Db, space: &Space) -> Space {
    now(db.spaces().get(space.id())).expect("the handle holds the space")
}

/// A space A created, a project with a person A drew a key for, and B,
/// opened before A wrote the project.
fn person_beside(dir: &TempDir) -> (Db, Space, Db, ObjectId) {
    let a = open_at(dir);
    let space = now(a.spaces().create()).unwrap();
    let b = open_at(dir);
    let anna = now(space.create("projects", [("name", Value::from("Anna"))]))
        .unwrap()
        .ids[0];
    (a, space, b, anna)
}

#[test]
fn a_handle_writes_a_personal_field_of_a_person_another_handle_drew() {
    let dir = TempDir::new();
    let (a, space, b, anna) = person_beside(&dir);
    let in_b = held(&b, &space);

    now(in_b.update("projects", anna, [("name", Value::from("Anna B"))])).unwrap();

    assert_eq!(name(&in_b, anna).as_deref(), Some("Anna B"));
    assert_eq!(name(&space, anna).as_deref(), Some("Anna B"));
    drop((a, b));
}

#[test]
fn a_failed_commit_beside_leaves_the_other_handles_person_readable() {
    let dir = TempDir::new();
    let (a, space, b, anna) = person_beside(&dir);
    let in_b = held(&b, &space);
    assert_eq!(name(&in_b, anna).as_deref(), Some("Anna"));

    crate::elsewhere::hook::fail_next_commit();
    assert!(now(in_b.create("projects", [("name", Value::from("Ben"))])).is_err());

    assert_eq!(name(&space, anna).as_deref(), Some("Anna"), "on A");
    assert_eq!(name(&in_b, anna).as_deref(), Some("Anna"), "on B");
    drop((a, b, in_b, space));
    let c = open_at(&dir);
    let spaces: Vec<_> = c.lock().view.spaces().collect();
    let reopened = spaces
        .into_iter()
        .filter_map(|id| now(c.spaces().get(crate::SpaceId(id))).ok())
        .find(|space| now(space.get("projects", anna)).unwrap().is_some())
        .expect("the space");
    assert_eq!(
        name(&reopened, anna).as_deref(),
        Some("Anna"),
        "after a reopen"
    );
}

#[test]
fn a_person_another_handle_erased_is_not_opened_by_a_follow() {
    let dir = TempDir::new();
    let (a, space, b, anna) = person_beside(&dir);
    let in_b = held(&b, &space);
    // B follows A's write and opens with A's key.
    assert_eq!(name(&in_b, anna).as_deref(), Some("Anna"));
    let key = *a.lock().spaces[&space.id().0]
        .person_keys
        .keys()
        .next()
        .expect("A's key");

    erase_key(&a, &space, key);

    assert_eq!(name(&in_b, anna), None, "B reads the erased field as unset");
    assert!(
        !b.lock()
            .view
            .person_keys_opened(space.id().0)
            .contains(&key)
    );
    assert!(!b.lock().spaces[&space.id().0].opened.contains(&key));
}

#[test]
fn a_space_another_handle_created_is_read_while_a_third_connection_holds_the_write_lock() {
    let dir = TempDir::new();
    let a = open_at(&dir);
    now(a.spaces().create()).unwrap();
    let b = open_at(&dir);
    let space = now(a.spaces().create()).unwrap();
    let anna = now(space.create("projects", [("name", Value::from("Anna"))]))
        .unwrap()
        .ids[0];
    let other =
        rusqlite::Connection::open(dir.0.join("data").join(crate::db::DATABASE_FILE)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();

    let start = Instant::now();
    let in_b = held(&b, &space);
    let read = name(&in_b, anna);
    let took = start.elapsed();

    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(read.as_deref(), Some("Anna"));
    assert!(took < Duration::from_secs(1), "the read took {took:?}");
}

/// A person key another handle's final shred destroyed is let go of at
/// once by a handle that held it, without a write of its own: a second
/// handle that stays open keeps no key material the member destroyed
/// (RFC 0008, "A shred is final when accepted"; NOC-1080).
#[test]
fn a_person_key_another_handle_shredded_for_good_is_let_go_of_by_a_follow() {
    let dir = TempDir::new();
    let (a, space, b, anna) = person_beside(&dir);
    // A writer of a second account, whose account signs the shred off:
    // the shred is final, not provisional.
    let signer = now(Db::open_as(
        OpenOptions::new(&crate::personal_write_tests::lock()).in_memory(),
        [7; 32],
        [7 ^ 0x80; 32],
        space::other_account(1),
    ))
    .unwrap();
    super::erase::add_now(&space, &signer, crate::members::Role::Writer);
    let in_b = held(&b, &space);
    assert_eq!(name(&in_b, anna).as_deref(), Some("Anna"));
    let key = *a.lock().spaces[&space.id().0]
        .person_keys
        .keys()
        .next()
        .expect("A's key");
    assert!(
        b.lock().spaces[&space.id().0]
            .person_keys
            .contains_key(&key)
    );

    let performer = a.lock().member.key().id();
    super::person_keys::write(
        &a,
        &space,
        ncdb_core::membership::Entry::Shred(ncdb_core::membership::ShredEntry {
            person_key: key,
            sign_off: ncdb_core::membership::SignOff::sign(
                &space::other_account(1),
                space.id().0,
                key,
                performer,
            ),
        }),
    );
    let destroyed = a.lock().spaces[&space.id().0]
        .checks
        .resolved()
        .person_key(key)
        .is_some_and(|key| key.destroyed());
    assert!(destroyed, "the shred is final");

    assert_eq!(name(&in_b, anna), None);
    let inner = b.lock();
    assert!(
        !inner.spaces[&space.id().0].person_keys.contains_key(&key),
        "B holds no key"
    );
    assert!(!inner.view.person_keys_opened(space.id().0).contains(&key));
}
