//! A keystore that holds a database's entry but refuses it to this build
//! (RFC 0003, "The member key", "A build the keystore keeps out"; NOC-987
//! B plus C): opening fails with `KeyStoreAccessDenied`, whose message names
//! the path and the entry and says what to do, and nothing is written over
//! the refused entry. A locked keystore, or an entry that does not exist,
//! stays `KeyStoreUnavailable`. A fake keystore stands in for the macOS
//! keychain, so CI on every platform tests the rule; the macOS workflow
//! (.github/workflows/macos-keychain.yml) tests it against the keychain.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use zeroize::Zeroizing;

use super::store::{self, Refusal, SecretStore};
use crate::{Db, Error, ErrorCode, OpenOptions};

const LOCK: &str = include_str!("../../tests/model/model.lock.json");

/// A keystore in memory that refuses every read while `refusal` is set, as
/// the keychain refuses a build it does not admit, and counts its writes.
#[derive(Clone, Default)]
struct Keychain {
    entries: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    refusal: Arc<Mutex<Option<Refusal>>>,
    writes: Arc<Mutex<usize>>,
}

impl Keychain {
    fn refuse(&self, refusal: Refusal) {
        *self.refusal.lock().unwrap() = Some(refusal);
    }

    fn store(&self) -> impl Fn() -> Result<Box<dyn SecretStore>, keyring_core::Error> + '_ {
        move || Ok(Box::new(self.clone()))
    }

    fn writes(&self) -> usize {
        *self.writes.lock().unwrap()
    }
}

impl SecretStore for Keychain {
    fn get(&self, user: &str) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
        if let Some(refusal) = *self.refusal.lock().unwrap() {
            let failure = keyring_core::Error::PlatformFailure("refused".into());
            return Err(store::refused(user, refusal, failure));
        }
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(user)
            .cloned()
            .map(Zeroizing::new))
    }

    fn set(&self, user: &str, record: &[u8]) -> Result<(), Error> {
        *self.writes.lock().unwrap() += 1;
        self.entries
            .lock()
            .unwrap()
            .insert(user.to_owned(), record.to_vec());
        Ok(())
    }

    fn delete(&self, user: &str) -> Result<(), Error> {
        *self.writes.lock().unwrap() += 1;
        self.entries.lock().unwrap().remove(user);
        Ok(())
    }
}

/// A directory of its own, removed when dropped.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let unique = format!(
            "nocentraldb-refused-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        let dir = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The keychain reports itself unlocked and holds the item.
const DENIED: Refusal = Refusal {
    unlocked: true,
    exists: true,
};

#[test]
fn a_build_the_keystore_refuses_gets_key_store_access_denied_and_nothing_is_written() {
    let dir = Dir::new("denied");
    let data = dir.0.join("data");
    let keychain = Keychain::default();
    drop(Db::open_with_store(OpenOptions::new(LOCK).path(&data), &keychain.store()).unwrap());
    let written = keychain.writes();
    keychain.refuse(DENIED);

    let error =
        Db::open_with_store(OpenOptions::new(LOCK).path(&data), &keychain.store()).unwrap_err();

    assert_eq!(error.code(), ErrorCode::KeyStoreAccessDenied);
    assert_eq!(
        keychain.writes(),
        written,
        "the refused entry is left as it is"
    );
    assert_eq!(keychain.entries.lock().unwrap().len(), 1);
}

#[test]
fn the_message_names_the_path_and_the_entry_and_says_what_to_do() {
    let dir = Dir::new("message");
    let data = dir.0.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let path = data.canonicalize().unwrap().to_string_lossy().into_owned();
    let failure = keyring_core::Error::PlatformFailure("refused".into());

    let error = store::refused(&path, DENIED, failure);

    assert_eq!(error.code(), ErrorCode::KeyStoreAccessDenied);
    let message = error.to_string();
    for words in [
        path.as_str(),
        "nocentraldb",
        "Keychain Access",
        "new path",
        "pair",
        "recovery code",
    ] {
        assert!(message.contains(words), "{words:?} is not in: {message}");
    }
    assert!(
        !message.contains("key_file"),
        "a key file would not help: {message}"
    );
}

#[test]
fn a_locked_keychain_or_a_missing_item_stays_key_store_unavailable() {
    for refusal in [
        Refusal {
            unlocked: false,
            exists: true,
        },
        Refusal {
            unlocked: true,
            exists: false,
        },
        Refusal {
            unlocked: false,
            exists: false,
        },
    ] {
        let failure = keyring_core::Error::PlatformFailure("refused".into());

        let error = store::refused("/a/database", refusal, failure);

        assert_eq!(error.code(), ErrorCode::KeyStoreUnavailable, "{refusal:?}");
        assert!(error.to_string().contains("key_file"), "{error}");
    }
}
