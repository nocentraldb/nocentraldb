//! Deleting a closed database natively (NOC-531): its directory's files
//! and its keystore entry or key file. A database that reached a relay and
//! holds changes no relay confirmed is refused unless the app discards
//! them, and an open one is never deleted. A fake keystore stands in for
//! the platform's, as in the keystore's own tests.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use zeroize::Zeroizing;

use crate::delete::{Deleting, delete_at};
use crate::keys::SecretStore;
use crate::{Db, Error, ErrorCode, OpenOptions};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

/// A keystore in memory.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl Fake {
    fn users(&self) -> Vec<String> {
        self.0.lock().unwrap().keys().cloned().collect()
    }

    fn store(&self) -> impl Fn() -> Result<Box<dyn SecretStore>, keyring_core::Error> + '_ {
        move || Ok(Box::new(self.clone()))
    }
}

impl SecretStore for Fake {
    fn get(&self, user: &str) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(user)
            .cloned()
            .map(Zeroizing::new))
    }

    fn set(&self, user: &str, record: &[u8]) -> Result<(), Error> {
        self.0
            .lock()
            .unwrap()
            .insert(user.to_owned(), record.to_vec());
        Ok(())
    }

    fn delete(&self, user: &str) -> Result<(), Error> {
        self.0.lock().unwrap().remove(user);
        Ok(())
    }
}

/// No keystore, as on a machine without a Secret Service.
fn unavailable() -> Result<Box<dyn SecretStore>, keyring_core::Error> {
    Err(keyring_core::Error::NoDefaultStore)
}

/// A directory of its own, removed when dropped.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let unique: String = (0..8).map(|_| format!("{:02x}", rand_byte())).collect();
        let dir = std::env::temp_dir().join(format!("nocentraldb-delete-{name}-{unique}"));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

fn rand_byte() -> u8 {
    let mut byte = [0];
    getrandom::fill(&mut byte).unwrap();
    byte[0]
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the SDK never waits on the device"),
    }
}

/// A database at `data` with keys in `store`, holding a space with one
/// task: changes no relay confirmed. Closed when it returns.
fn written(data: &std::path::Path, store: &Fake) {
    let db = Db::open_with_store(OpenOptions::new(LOCK).path(data), &store.store()).unwrap();
    let space = run(db.spaces().create()).unwrap();
    run(space.write(|tx| {
        tx.create("tasks", [("title", crate::Value::from("Import"))])?;
        Ok(())
    }))
    .unwrap();
}

/// Marks the database at `data` as one a relay answered, with every
/// change of its log confirmed when `confirmed` is true.
fn reached(data: &std::path::Path, confirmed: bool) {
    let conn = rusqlite::Connection::open(data.join("nocentraldb.sqlite")).unwrap();
    conn.execute(
        "INSERT INTO meta (key, value) VALUES ('relay_epoch', ?1)",
        ["07".repeat(16)],
    )
    .unwrap();
    if confirmed {
        conn.execute("UPDATE log SET relay_position = local_position", [])
            .unwrap();
    }
}

fn keep() -> Deleting {
    Deleting::default()
}

fn discard() -> Deleting {
    Deleting {
        discard_unconfirmed: true,
        ..Deleting::default()
    }
}

#[test]
fn a_database_that_never_reached_a_relay_is_deleted_with_its_keystore_entry() {
    let dir = Dir::new("local");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    assert_eq!(store.users().len(), 1);

    delete_at(&data, &keep(), &store.store()).unwrap();

    assert!(!data.exists(), "the directory is gone");
    assert!(store.users().is_empty(), "the keystore entry is gone");
}

#[test]
fn a_database_whose_changes_the_relay_all_confirmed_is_deleted() {
    let dir = Dir::new("confirmed");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    reached(&data, true);

    delete_at(&data, &keep(), &store.store()).unwrap();

    assert!(!data.exists());
    assert!(store.users().is_empty());
}

#[test]
fn a_database_with_unconfirmed_changes_after_reaching_a_relay_is_refused_and_kept() {
    let dir = Dir::new("unconfirmed");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    reached(&data, false);

    let error = delete_at(&data, &keep(), &store.store()).unwrap_err();

    assert_eq!(error.code(), ErrorCode::InvalidValue);
    assert!(error.to_string().contains("discard"), "{error}");
    assert!(
        data.join("nocentraldb.sqlite").exists(),
        "nothing is deleted"
    );
    assert_eq!(store.users().len(), 1, "the keys stay");
    // It still opens with its keys.
    Db::open_with_store(OpenOptions::new(LOCK).path(&data), &store.store()).unwrap();
}

#[test]
fn discarding_unconfirmed_changes_deletes_the_database() {
    let dir = Dir::new("discard");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    reached(&data, false);

    delete_at(&data, &discard(), &store.store()).unwrap();

    assert!(!data.exists());
    assert!(store.users().is_empty());
}

#[test]
fn an_open_database_is_refused_and_kept() {
    let dir = Dir::new("open");
    let data = dir.0.join("data");
    let store = Fake::default();
    let db = Db::open_with_store(OpenOptions::new(LOCK).path(&data), &store.store()).unwrap();

    let error = delete_at(&data, &discard(), &store.store()).unwrap_err();

    assert_eq!(error.code(), ErrorCode::InvalidValue);
    assert!(data.join("nocentraldb.sqlite").exists());
    assert_eq!(store.users().len(), 1);
    // Closed, it is deleted.
    drop(db);
    delete_at(&data, &keep(), &store.store()).unwrap();
    assert!(!data.exists());
}

#[test]
fn a_database_that_does_not_exist_deletes_what_is_left_of_it() {
    let dir = Dir::new("gone");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    // The files went, the keystore entry stayed behind.
    std::fs::remove_dir_all(&data).unwrap();
    assert_eq!(store.users().len(), 1);

    delete_at(&data, &keep(), &store.store()).unwrap();
    assert!(store.users().is_empty());
    // Nothing left: it resolves again.
    delete_at(&data, &keep(), &store.store()).unwrap();
}

#[test]
fn a_named_key_file_is_deleted_with_the_database() {
    let dir = Dir::new("key-file");
    let data = dir.0.join("data");
    let key_file = dir.0.join("member.keys");
    Db::open_with_store(
        OpenOptions::new(LOCK).path(&data).key_file(&key_file),
        &unavailable,
    )
    .unwrap();
    assert!(key_file.exists());

    let deleting = Deleting {
        key_file: Some(key_file.clone()),
        ..Deleting::default()
    };
    delete_at(&data, &deleting, &unavailable).unwrap();

    assert!(!data.exists());
    assert!(!key_file.exists());
}

/// A keystore that holds every entry the fake holds but refuses each to
/// this build, as the macOS keychain refuses a build it does not admit
/// (RFC 0003, "The member key"; NOC-987 B plus C).
struct Denying(Fake);

impl SecretStore for Denying {
    fn get(&self, user: &str) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
        let refusal = crate::keys::store::Refusal {
            unlocked: true,
            exists: true,
        };
        let failure = keyring_core::Error::PlatformFailure("refused".into());
        Err(crate::keys::store::refused(user, refusal, failure))
    }

    fn set(&self, user: &str, record: &[u8]) -> Result<(), Error> {
        self.0.set(user, record)
    }

    fn delete(&self, user: &str) -> Result<(), Error> {
        self.0.delete(user)
    }
}

#[test]
fn a_database_whose_entry_the_keystore_refuses_is_not_deleted() {
    let dir = Dir::new("denied");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    let denying = || Ok(Box::new(Denying(store.clone())) as Box<dyn SecretStore>);

    let error = delete_at(&data, &discard(), &denying).unwrap_err();

    assert_eq!(error.code(), ErrorCode::KeyStoreAccessDenied);
    assert!(data.join("nocentraldb.sqlite").exists(), "the files stay");
    assert_eq!(store.users().len(), 1, "the entry stays");
}

#[test]
fn without_a_keystore_or_a_key_file_nothing_is_deleted() {
    let dir = Dir::new("no-keystore");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);

    let error = delete_at(&data, &keep(), &unavailable).unwrap_err();

    assert_eq!(error.code(), ErrorCode::KeyStoreUnavailable);
    assert!(error.to_string().contains("key_file"), "{error}");
    assert!(data.join("nocentraldb.sqlite").exists());
}

#[test]
fn files_the_sdk_did_not_write_stay_in_the_directory() {
    let dir = Dir::new("other-files");
    let data = dir.0.join("data");
    let store = Fake::default();
    written(&data, &store);
    std::fs::write(data.join("notes.txt"), "the app's").unwrap();

    delete_at(&data, &keep(), &store.store()).unwrap();

    assert!(!data.join("nocentraldb.sqlite").exists());
    assert!(data.join("notes.txt").exists());
    assert!(store.users().is_empty());
}

#[test]
fn the_public_call_deletes_a_database_whose_keys_are_in_a_named_key_file() {
    let dir = Dir::new("public");
    let data = dir.0.join("data");
    let key_file = dir.0.join("member.keys");
    Db::open_with_store(
        OpenOptions::new(LOCK).path(&data).key_file(&key_file),
        &unavailable,
    )
    .unwrap();

    run(crate::delete_database_with(
        &data,
        crate::DeleteDatabase {
            key_file: Some(key_file.clone()),
            ..crate::DeleteDatabase::default()
        },
    ))
    .unwrap();

    assert!(!data.exists());
    assert!(!key_file.exists());
}

#[test]
fn the_public_call_refuses_unconfirmed_changes_unless_they_are_discarded() {
    let dir = Dir::new("public-discard");
    let data = dir.0.join("data");
    let key_file = dir.0.join("member.keys");
    let db = Db::open_with_store(
        OpenOptions::new(LOCK).path(&data).key_file(&key_file),
        &unavailable,
    )
    .unwrap();
    let space = run(db.spaces().create()).unwrap();
    drop((space, db));
    reached(&data, false);
    let keep = crate::DeleteDatabase {
        key_file: Some(key_file.clone()),
        ..crate::DeleteDatabase::default()
    };

    let refused = run(crate::delete_database_with(&data, keep.clone())).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    assert!(data.join("nocentraldb.sqlite").exists());

    let discard = crate::DeleteDatabase {
        discard_unconfirmed: true,
        ..keep
    };
    run(crate::delete_database_with(&data, discard)).unwrap();
    assert!(!data.exists());
}
