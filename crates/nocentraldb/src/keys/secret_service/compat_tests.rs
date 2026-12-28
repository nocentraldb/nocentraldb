//! The device's entry across the move of the Linux keystore to the store
//! carried here (NOC-408), against a real Secret Service: an entry that
//! `zbus-secret-service-keyring-store` 1.0.1 wrote reads with the SDK's
//! store, and one the SDK writes now is the same item, with the same
//! attributes, label and content type, and reads with 1.0.1.
//!
//! The earlier store is the program in `scripts/secret-service-compat`,
//! whose path the variable `NCDB_SECRET_SERVICE_COMPAT` names. Ignored by
//! default, since it needs a Secret Service and that program; the workflow
//! `linux-secret-service.yml` runs it under gnome-keyring in
//! `dbus-run-session` (`scripts/secret-service-compat/README.md`).

use std::collections::{BTreeMap, HashMap};
use std::process::Command;

use secret_service::EncryptionType;
use secret_service::blocking::SecretService;

use super::super::store;
use super::super::{Keys, random};

/// The service of every entry the SDK writes.
const SERVICE: &str = "nocentraldb";

#[test]
#[ignore = "needs a Secret Service and scripts/secret-service-compat; see its README.md"]
fn an_entry_the_earlier_store_wrote_opens_the_same_keys() {
    let platform = store::platform().unwrap();
    let dir = Dir::new("earlier");
    let user = store::user(&dir.0).unwrap();
    let keys = Keys::generate();

    earlier(&["write", &user, &hex(&keys.encode())]);
    let read = store::from_store(&*platform, &dir.0, true, || unreachable!()).unwrap();

    assert_eq!(read.member.key().id(), keys.member.key().id());
    assert!(read.encode() == keys.encode());
    assert!(!read.upgraded);
    platform.delete(&user).unwrap();
}

#[test]
#[ignore = "needs a Secret Service and scripts/secret-service-compat; see its README.md"]
fn the_sdk_writes_its_entry_as_the_earlier_store_did() {
    let platform = store::platform().unwrap();
    let (earlier_dir, sdk_dir) = (Dir::new("by-earlier"), Dir::new("by-sdk"));
    let earlier_user = store::user(&earlier_dir.0).unwrap();
    let sdk_user = store::user(&sdk_dir.0).unwrap();
    let record = (0..=255u8).collect::<Vec<u8>>();

    earlier(&["write", &earlier_user, &hex(&record)]);
    platform.set(&sdk_user, &record).unwrap();

    let by_earlier = item(&earlier_user);
    let by_sdk = item(&sdk_user);
    assert_eq!(by_sdk, by_earlier.with_user(&earlier_user, &sdk_user));
    assert_eq!(
        by_sdk.attributes.keys().collect::<Vec<_>>(),
        ["service", "username"].iter().collect::<Vec<_>>(),
        "only the attributes the earlier store set, beside the Secret Service's own"
    );
    assert_eq!(by_sdk.label, format!("keyring:{sdk_user}@{SERVICE}"));
    assert_eq!(earlier(&["read", &sdk_user]), hex(&record));
    platform.delete(&earlier_user).unwrap();
    platform.delete(&sdk_user).unwrap();
}

#[test]
#[ignore = "needs a Secret Service and scripts/secret-service-compat; see its README.md"]
fn the_sdk_rewrites_an_earlier_entry_in_place() {
    let platform = store::platform().unwrap();
    let dir = Dir::new("rewritten");
    let user = store::user(&dir.0).unwrap();

    earlier(&["write", &user, "0102"]);
    let before = item(&user);
    platform.set(&user, &[3, 4]).unwrap();

    assert_eq!(
        item(&user),
        before,
        "the same item, unchanged but for its secret"
    );
    assert_eq!(earlier(&["read", &user]), "0304");
    assert_eq!(
        platform.get(&user).unwrap().map(|record| record.to_vec()),
        Some(vec![3, 4])
    );
    platform.delete(&user).unwrap();
    assert_eq!(earlier(&["read", &user]), "none");
}

/// What the Secret Service holds about an item, beside its secret.
#[derive(Debug, PartialEq, Eq)]
struct Item {
    /// The collection the item lies in.
    collection: String,
    /// The attributes the store set, without those the Secret Service adds
    /// itself (gnome-keyring's `xdg:schema`).
    attributes: BTreeMap<String, String>,
    label: String,
    content_type: String,
}

impl Item {
    /// This item as the entry of `to`, where it is the entry of `from`.
    fn with_user(&self, from: &str, to: &str) -> Item {
        let mut attributes = self.attributes.clone();
        attributes.insert("username".to_string(), to.to_string());
        Item {
            collection: self.collection.clone(),
            attributes,
            label: self.label.replace(from, to),
            content_type: self.content_type.clone(),
        }
    }
}

/// The one item that holds the entry of `user`, read straight from the
/// Secret Service.
fn item(user: &str) -> Item {
    let ss = SecretService::connect(EncryptionType::Dh).unwrap();
    let found = ss
        .search_items(HashMap::from([("service", SERVICE), ("username", user)]))
        .unwrap();
    assert!(found.locked.is_empty(), "no locked item");
    let [item] = &found.unlocked[..] else {
        panic!("one item, found {}", found.unlocked.len());
    };
    let path = item.item_path.to_string();
    Item {
        collection: path[..path.rfind('/').unwrap()].to_string(),
        attributes: item
            .get_attributes()
            .unwrap()
            .into_iter()
            .filter(|(name, _)| !name.starts_with("xdg:"))
            .collect(),
        label: item.get_label().unwrap(),
        content_type: item.get_secret_content_type().unwrap(),
    }
}

/// Runs the earlier store with `args`, and returns what it printed.
fn earlier(args: &[&str]) -> String {
    let program = std::env::var("NCDB_SECRET_SERVICE_COMPAT")
        .expect("NCDB_SECRET_SERVICE_COMPAT names the program of scripts/secret-service-compat");
    let output = Command::new(program).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A directory of its own, removed when dropped.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let unique = format!("nocentraldb-secret-service-{name}-{}", hex(&*random()));
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
