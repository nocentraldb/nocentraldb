//! The keys in the platform keystore (RFC 0003, "How the SDK hides keys";
//! RFC 0009, "The Rust SDK" and "Open and close"): the Keychain on macOS, the Credential Manager on
//! Windows and the Secret Service on Linux, through `keyring-core`. One
//! entry holds a database's key record, under the service `nocentraldb`
//! and, as its user, the canonical path of the database's directory.
//!
//! A keystore that cannot be reached, or is locked, is
//! `KeyStoreUnavailable`, whose message names `key_file`; the SDK never
//! falls back to a key file the app did not name (RFC 0003, "The member key").
//! A macOS keychain that is unlocked and holds the entry, but refuses it to
//! this build, is `KeyStoreAccessDenied`, whose message names the entry and
//! says what to do; the SDK never deletes or replaces a refused entry, and
//! updates an entry it may read in place.

use std::path::Path;
use std::sync::Arc;

use keyring_core::{CredentialStore, Error as KeyringError};
use zeroize::Zeroizing;

use super::Keys;
use crate::error::{Error, ErrorCode};

/// The service of every entry the SDK writes.
const SERVICE: &str = "nocentraldb";

/// Where a database's key record is kept, by the database's user name.
pub(crate) trait SecretStore: Send + Sync {
    /// The record of `user`, or `None` when there is none.
    fn get(&self, user: &str) -> Result<Option<Zeroizing<Vec<u8>>>, Error>;
    /// Keeps `record` as the record of `user`.
    fn set(&self, user: &str, record: &[u8]) -> Result<(), Error>;
    /// Removes the record of `user`.
    #[cfg_attr(any(not(test), target_arch = "wasm32"), allow(dead_code))]
    fn delete(&self, user: &str) -> Result<(), Error>;
}

/// The keys of the database in `dir`, which must exist, from `store`. When
/// the store holds none and the database did not exist, `new` keys are
/// drawn and kept there. An existing database whose entry is gone fails
/// with `StorageFailed`: new keys would hold none of its spaces' keys. A
/// record of format 1 is kept again as format 2.
pub(crate) fn from_store(
    store: &dyn SecretStore,
    dir: &Path,
    database_existed: bool,
    new: impl FnOnce() -> Keys,
) -> Result<Keys, Error> {
    let user = user(dir)?;
    match store.get(&user)? {
        Some(record) => {
            let keys = Keys::decode(&record).ok_or_else(|| {
                Error::new(
                    ErrorCode::StorageFailed,
                    crate::texts::error::KEYSTORE_ENTRY_FORMAT,
                )
            })?;
            if keys.upgraded {
                store.set(&user, &keys.encode())?;
            }
            Ok(keys)
        }
        None if database_existed => Err(Error::new(
            ErrorCode::StorageFailed,
            crate::texts::error::KEYSTORE_KEYS_MISSING,
        )),
        None => {
            let keys = new();
            store.set(&user, &keys.encode())?;
            Ok(keys)
        }
    }
}

/// The user name of the entry of the database in `dir`, which must exist:
/// its canonical path.
pub(crate) fn user(dir: &Path) -> Result<String, Error> {
    let dir = dir
        .canonicalize()
        .map_err(|error| super::io(crate::texts::part::DATABASE_DIRECTORY_NOT_FOUND, &error))?;
    Ok(dir.to_string_lossy().into_owned())
}

/// The platform's keystore, or the keystore's error when none is
/// reachable, which [`unavailable`] turns into the SDK's.
pub(crate) fn platform() -> Result<Box<dyn SecretStore>, KeyringError> {
    Ok(Box::new(Platform(store()?)))
}

#[cfg(target_os = "macos")]
fn store() -> Result<Arc<CredentialStore>, KeyringError> {
    Ok(apple_native_keyring_store::keychain::Store::new()?)
}

#[cfg(target_os = "windows")]
fn store() -> Result<Arc<CredentialStore>, KeyringError> {
    Ok(windows_native_keyring_store::Store::new()?)
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "android"))
))]
fn store() -> Result<Arc<CredentialStore>, KeyringError> {
    Ok(super::secret_service::Store::new()?)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    all(
        unix,
        not(any(target_os = "macos", target_os = "ios", target_os = "android"))
    )
)))]
fn store() -> Result<Arc<CredentialStore>, KeyringError> {
    Err(KeyringError::NoDefaultStore)
}

/// The platform's keystore.
struct Platform(Arc<CredentialStore>);

impl Platform {
    fn entry(&self, user: &str) -> Result<keyring_core::Entry, Error> {
        self.0
            .build(SERVICE, user, None)
            .map_err(|error| failed(error, Access::Read))
    }
}

impl SecretStore for Platform {
    fn get(&self, user: &str) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
        let unlocked_before = unlocked();
        match self.entry(user)?.get_secret() {
            Ok(record) => Ok(Some(Zeroizing::new(record))),
            Err(KeyringError::NoEntry) => Ok(None),
            Err(error) => Err(read_failed(user, unlocked_before, error)),
        }
    }

    fn set(&self, user: &str, record: &[u8]) -> Result<(), Error> {
        self.entry(user)?
            .set_secret(record)
            .map_err(|error| failed(error, Access::Write))
    }

    fn delete(&self, user: &str) -> Result<(), Error> {
        match self.entry(user)?.delete_credential() {
            Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
            Err(error) => Err(failed(error, Access::Remove)),
        }
    }
}

/// Whether the keystore reports itself unlocked, read before a read of an
/// entry: on macOS, the keychain's own state; elsewhere it is not asked.
#[cfg(target_os = "macos")]
fn unlocked() -> bool {
    super::keychain::unlocked()
}

#[cfg(not(target_os = "macos"))]
fn unlocked() -> bool {
    false
}

/// A read of the entry of `user` that failed with `error`, with the
/// keystore unlocked before it or not: on macOS, a read the keychain refused
/// is [`refused`]; any other failure is [`failed`].
fn read_failed(user: &str, unlocked_before: bool, error: KeyringError) -> Error {
    #[cfg(target_os = "macos")]
    if let Some(refusal) = super::keychain::refusal(SERVICE, user, unlocked_before, &error) {
        return refused(user, refusal, error);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (user, unlocked_before);
    failed(error, Access::Read)
}

/// What a call did to the keystore's entry when it failed, which a failed
/// call's message says on macOS, with the keychain's status (NOC-1081).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// A read of the entry, or the lookup before any access.
    Read,
    /// A write of the entry.
    Write,
    /// A removal of the entry.
    Remove,
}

/// A keystore that refuses: `KeyStoreUnavailable` when it cannot be reached
/// or refuses access, `StorageFailed` otherwise. The message carries the
/// kind of the failure, never a secret: an entry's bytes are left out.
fn failed(error: KeyringError, access: Access) -> Error {
    match error {
        KeyringError::PlatformFailure(_)
        | KeyringError::NoStorageAccess(_)
        | KeyringError::NoDefaultStore => unavailable(error, access),
        KeyringError::BadEncoding(_) | KeyringError::BadDataFormat(..) => Error::new(
            ErrorCode::StorageFailed,
            crate::texts::error::KEYSTORE_ENTRY_UNREADABLE,
        ),
        error => Error::new(
            ErrorCode::StorageFailed,
            crate::texts::error::keystore_failed(error),
        ),
    }
}

/// What the keystore reports beside a refused read: whether it is unlocked,
/// and whether it holds the entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) struct Refusal {
    /// The keystore reports itself unlocked.
    pub(crate) unlocked: bool,
    /// The keystore holds the entry of the database.
    pub(crate) exists: bool,
}

/// A read of the entry of `user` that the keystore refused with `error`.
/// `KeyStoreAccessDenied` when the keystore reports itself unlocked and
/// holds the entry, whose message names the entry and says what to do;
/// otherwise `KeyStoreUnavailable`, as for a locked keystore (RFC 0003,
/// "The member key", "A build the keystore keeps out").
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub(crate) fn refused(user: &str, refusal: Refusal, error: KeyringError) -> Error {
    match refusal {
        Refusal {
            unlocked: true,
            exists: true,
        } => Error::new(
            ErrorCode::KeyStoreAccessDenied,
            crate::texts::error::keystore_access_denied(user),
        ),
        _ => unavailable(error, Access::Read),
    }
}

/// `KeyStoreUnavailable` for a call that did `access`, whose message names
/// `key_file` (RFC 0009, "Open and close").
pub(crate) fn unavailable(error: KeyringError, access: Access) -> Error {
    let status = status(&error);
    Error::new(
        ErrorCode::KeyStoreUnavailable,
        crate::texts::error::keystore_unreachable(kind(&error, access, status)),
    )
}

/// `KeyStoreUnavailable` for a keystore that could not be opened, before
/// any access to an entry: its message names no access and no status.
pub(crate) fn unreachable(error: KeyringError) -> Error {
    Error::new(
        ErrorCode::KeyStoreUnavailable,
        crate::texts::error::keystore_unreachable(kind(&error, Access::Read, None)),
    )
}

/// The status code the macOS keychain reported for a failure; none
/// elsewhere.
#[cfg(target_os = "macos")]
fn status(error: &KeyringError) -> Option<i32> {
    super::keychain::code(error)
}

#[cfg(not(target_os = "macos"))]
fn status(_: &KeyringError) -> Option<i32> {
    None
}

/// What failed, without anything the error holds: for a platform failure
/// with the keychain's `status`, also whether it was a read, a write or a
/// removal, and the status (NOC-1081).
pub(crate) fn kind(error: &KeyringError, access: Access, status: Option<i32>) -> String {
    use crate::texts::part;
    match (error, status) {
        (KeyringError::PlatformFailure(_), Some(status)) => match access {
            Access::Read => part::keystore_read_failed_with_status(status),
            Access::Write => part::keystore_write_failed_with_status(status),
            Access::Remove => part::keystore_remove_failed_with_status(status),
        },
        (KeyringError::PlatformFailure(_), None) => part::KEYSTORE_PLATFORM_FAILED.to_owned(),
        (KeyringError::NoStorageAccess(_), _) => part::KEYSTORE_ACCESS_REFUSED.to_owned(),
        (KeyringError::NoDefaultStore, _) => part::KEYSTORE_NONE.to_owned(),
        _ => part::KEYSTORE_OTHER_FAILURE.to_owned(),
    }
}
