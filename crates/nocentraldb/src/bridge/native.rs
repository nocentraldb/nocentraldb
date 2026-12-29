//! The databases of a native host of the bridge, such as the Tauri plugin
//! (RFC 0020, "State in the core"): a directory that holds databases by
//! name, at most one open `Db` per name, and a session per page that opens
//! it. Each [`Bridge`] that [`Databases::session`] gives is one session:
//! its cursors, its rich-text leases, the spaces whose status it follows
//! and its answers to the relay and admission asks are its own, and the
//! database is shared. The database closes when its last session ends.
//!
//! A session's `open` takes what the browser's takes, a `name` under the
//! browser's rule, and the SDK's `version`, which must be this crate's: the
//! page and the plugin come from one release (RFC 0020, "The packages").
//! It never takes a path, a key file or `inMemory`: the directory is the
//! host's.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use ncdb_core::cbor::Value;

use super::asks::{self, Asks};
use super::{Bridge, Failed, get, invalid, text};
use crate::db::{Db, OpenOptions};
use crate::error::{Error, ErrorCode};

/// The version a page's SDK must send: this crate's, which the plugin and
/// `@nocentraldb/sdk` share (they release in lockstep).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The databases under one directory, shared by every session.
#[derive(Clone)]
pub struct Databases(Arc<Registry>);

struct Registry {
    dir: PathBuf,
    /// The directory of a key file per database, `<keys>/<name>.keys`,
    /// instead of the keystore: for a host's tests and CI on a machine
    /// without a keystore, or one that must not write to it.
    key_files: Option<PathBuf>,
    open: Mutex<BTreeMap<String, Shared>>,
    /// Held while a database opens, so that two sessions never open one
    /// name twice.
    opening: tokio::sync::Mutex<()>,
    next_session: AtomicU64,
}

/// One open database and what its sessions must agree on.
struct Shared {
    db: Db,
    lock: String,
    relay: RelayKind,
    admission: bool,
    asks: Asks,
    sessions: usize,
}

/// The relay a session names, compared between the sessions of one
/// database.
#[derive(Clone, PartialEq, Eq)]
enum RelayKind {
    None,
    Url(String),
    Function,
}

/// Where a session opened: its databases and the name it holds.
pub(super) struct Home {
    pub(super) databases: Databases,
    name: Option<String>,
}

impl Databases {
    /// The databases in `dir`, `dir/<name>/` each, with their keys in the
    /// platform keystore.
    pub fn new(dir: impl Into<PathBuf>) -> Databases {
        Databases::with(dir.into(), None)
    }

    /// The databases in `dir`, with each one's keys in a file beside it
    /// (`dir/<name>.keys`): for a host's tests on a machine without a
    /// keystore, never for an app.
    #[doc(hidden)]
    pub fn with_key_files(dir: impl Into<PathBuf>) -> Databases {
        let dir = dir.into();
        Databases::with(dir.clone(), Some(dir))
    }

    /// These databases, with each one's keys in a file in `keys`,
    /// `keys/<name>.keys`, instead of the platform keystore: for an app's
    /// tests and CI, which must not write to the keystore. Only the
    /// files' permissions protect the keys. Call it before the first
    /// session.
    pub fn key_files(self, keys: impl Into<PathBuf>) -> Databases {
        Databases::with(self.0.dir.clone(), Some(keys.into()))
    }

    fn with(dir: PathBuf, key_files: Option<PathBuf>) -> Databases {
        Databases(Arc::new(Registry {
            dir,
            key_files,
            open: Mutex::new(BTreeMap::new()),
            opening: tokio::sync::Mutex::new(()),
            next_session: AtomicU64::new(0),
        }))
    }

    /// A new session, with no database open yet.
    pub fn session(&self) -> Bridge {
        let mut bridge = Bridge::new();
        bridge.session = self.0.next_session.fetch_add(1, Ordering::Relaxed) + 1;
        bridge.home = Some(Home {
            databases: self.clone(),
            name: None,
        });
        bridge
    }

    /// Deletes the closed database `name` with its keys (RFC 0009,
    /// "Deleting a database"): its keystore entry, or its key file. A name
    /// that breaks the browser's rule, a database a session has open, or
    /// one that reached a relay and holds changes no relay confirmed while
    /// `discard_unconfirmed` is false, is `InvalidValue`, and nothing is
    /// deleted. A database that does not exist resolves.
    pub async fn delete(&self, name: &str, discard_unconfirmed: bool) -> Result<(), Error> {
        if !is_name(name) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::bridge::OPEN_TAKES_ANAME,
            ));
        }
        // No session opens it while it is deleted.
        let _opening = self.0.opening.lock().await;
        if self.registry().contains_key(name) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::DELETE_DATABASE_OPEN,
            ));
        }
        let deleting = crate::delete::Deleting {
            discard_unconfirmed,
            key_file: self.key_file(name),
        };
        crate::delete::delete_at(
            &self.0.dir.join(name),
            &deleting,
            &crate::keys::store::platform,
        )
    }

    /// The key file of the database `name`, when the keys are kept in files.
    fn key_file(&self, name: &str) -> Option<PathBuf> {
        let keys = self.0.key_files.as_ref()?;
        Some(keys.join(format!("{name}.keys")))
    }

    /// The names of the open databases, in order.
    pub fn open_names(&self) -> Vec<String> {
        self.registry().keys().cloned().collect()
    }

    fn registry(&self) -> MutexGuard<'_, BTreeMap<String, Shared>> {
        self.0
            .open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The browser's rule for a database's name (RFC 0006, "The browser").
fn is_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// `open` of a native session: opens the database `name` or joins it.
pub(super) async fn open(bridge: &mut Bridge, args: &Value) -> Result<(Db, Asks), Failed> {
    let databases = match &bridge.home {
        Some(home) => home.databases.clone(),
        None => unreachable!("only a native session opens here"),
    };
    let version = match get(args, "version") {
        Some(Value::Text(version)) => version.as_str(),
        _ => "(none)",
    };
    if version != VERSION {
        return Err(invalid(crate::texts::bridge::other_sdk_version(
            version, VERSION,
        )));
    }
    let name = match (get(args, "name"), get(args, "inMemory"), get(args, "path")) {
        (Some(Value::Text(name)), None | Some(Value::Bool(false)), None) if is_name(name) => {
            name.clone()
        }
        _ => return Err(invalid(crate::texts::bridge::OPEN_TAKES_ANAME)),
    };
    let lock = text(args, "lock")?.to_owned();
    let relay = match get(args, "relay") {
        Some(Value::Text(url)) => RelayKind::Url(url.clone()),
        Some(Value::Bool(true)) => RelayKind::Function,
        _ => RelayKind::None,
    };
    let admission = matches!(get(args, "admission"), Some(Value::Bool(true)));
    let _opening = databases.0.opening.lock().await;
    let joined = join(&databases, &name, (&lock, &relay, admission), args)?;
    let (db, asks) = match joined {
        Some(joined) => joined,
        None => {
            let asks = Asks::default();
            let mut options = OpenOptions::new(&lock).path(databases.0.dir.join(&name));
            // A page of a Tauri app opens it (NOC-757).
            options.page = true;
            if let Some(policy) = super::files::policy(args)? {
                options = options.files(policy);
            }
            if let Some(key_file) = databases.key_file(&name) {
                if let Some(keys) = key_file.parent() {
                    std::fs::create_dir_all(keys).map_err(|error| {
                        Failed::from(crate::keys::io(
                            crate::texts::part::DATABASE_DIRECTORY_UNCREATABLE,
                            &error,
                        ))
                    })?;
                }
                options = options.key_file(key_file);
            }
            match &relay {
                RelayKind::Url(url) => options = options.relay(url),
                RelayKind::Function => {
                    options.relay = Some(crate::relay::Relay::given(asks.relay()));
                }
                RelayKind::None => {}
            }
            if let Some(Value::Bool(true)) = get(args, "pairing") {
                options = options.pairing();
            }
            if let Some(Value::Text(words)) = get(args, "recover") {
                options = options.recover(words);
            }
            if admission {
                options.admission = Some(asks.fetch());
            }
            let db = Db::open(options).await.map_err(|error| {
                if error.code() == ErrorCode::KeyStoreUnavailable {
                    Failed::new(
                        "keyStoreUnavailable",
                        crate::texts::bridge::TAURI_KEY_STORE_UNAVAILABLE,
                    )
                } else {
                    Failed::from(error)
                }
            })?;
            databases.registry().insert(
                name.clone(),
                Shared {
                    db: db.clone(),
                    lock,
                    relay: relay.clone(),
                    admission,
                    asks: asks.clone(),
                    sessions: 1,
                },
            );
            (db, asks)
        }
    };
    if relay == RelayKind::Function {
        asks.hold(bridge.session, asks::RELAY);
    }
    if admission {
        asks.hold(bridge.session, asks::ADMISSION);
    }
    if let Some(home) = &mut bridge.home {
        home.name = Some(name);
    }
    Ok((db, asks))
}

/// Joins the open database `name`, when one is: the same lock, the same
/// relay and an admission function as the first session had, or the
/// session is refused.
fn join(
    databases: &Databases,
    name: &str,
    (lock, relay, admission): (&str, &RelayKind, bool),
    args: &Value,
) -> Result<Option<(Db, Asks)>, Failed> {
    let mut registry = databases.registry();
    let Some(shared) = registry.get_mut(name) else {
        return Ok(None);
    };
    if shared.lock != lock {
        return Err(Failed::new(
            "modelRefused",
            crate::texts::bridge::other_lock(name),
        ));
    }
    if shared.relay != *relay {
        return Err(invalid(crate::texts::bridge::other_relay(name)));
    }
    if shared.admission != admission {
        return Err(invalid(crate::texts::bridge::other_admission(name)));
    }
    if get(args, "recover").is_some() {
        return Err(invalid(crate::texts::bridge::recover_open_database(name)));
    }
    shared.sessions += 1;
    Ok(Some((shared.db.clone(), shared.asks.clone())))
}

/// The session ends: its asks go to the next session, and the database
/// closes once its last session ended.
pub(super) fn leave(bridge: &mut Bridge) {
    let session = bridge.session;
    let Some(home) = &mut bridge.home else {
        return;
    };
    let Some(name) = home.name.take() else {
        return;
    };
    let mut registry = home.databases.registry();
    let last = match registry.get_mut(&name) {
        Some(shared) => {
            shared.asks.leave(session);
            shared.sessions -= 1;
            shared.sessions == 0
        }
        None => false,
    };
    if last {
        registry.remove(&name);
    }
}

// A native host shares its sessions between threads: the Tauri plugin
// holds a session behind a lock that requires both.
const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<Bridge>();
};
