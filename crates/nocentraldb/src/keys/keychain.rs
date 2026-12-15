//! The macOS keychain's own signals beside a refused read (RFC 0003, "The
//! member key", "A build the keystore keeps out"; NOC-988): whether the read
//! was refused, whether the keychain is unlocked, and whether it holds the
//! entry. The entry lives in the user's default keychain, where
//! `apple-native-keyring-store` keeps it.

use std::ffi::c_void;

use keyring_core::Error as KeyringError;
use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
use security_framework::os::macos::keychain::{SecKeychain, SecPreferencesDomain};

use super::store::Refusal;

/// `errSecAuthFailed`: the person denied the prompt, or the keychain
/// refused this build.
const AUTH_FAILED: i32 = -25293;
/// `errSecInteractionNotAllowed`: the keychain would have asked, and no
/// prompt can be shown.
const INTERACTION_NOT_ALLOWED: i32 = -25308;
/// `errSecUserCanceled`: the person cancelled the prompt.
const USER_CANCELED: i32 = -128;
/// `kSecUnlockStateStatus`, the bit of a keychain's status that says it is
/// unlocked.
const UNLOCKED: u32 = 1;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    /// The status of `keychain`, or of the default keychain for null.
    fn SecKeychainGetStatus(keychain: *const c_void, status: *mut u32) -> i32;
}

/// What the keychain reports beside `error`, when `error` is a read it
/// refused; `None` for any other failure.
pub(crate) fn refusal(service: &str, account: &str, error: &KeyringError) -> Option<Refusal> {
    let KeyringError::PlatformFailure(failure) = error else {
        return None;
    };
    let code = failure
        .downcast_ref::<security_framework::base::Error>()?
        .code();
    if !matches!(code, AUTH_FAILED | INTERACTION_NOT_ALLOWED | USER_CANCELED) {
        return None;
    }
    Some(Refusal {
        unlocked: unlocked(),
        exists: exists(service, account),
    })
}

/// Whether the default keychain reports itself unlocked.
fn unlocked() -> bool {
    let mut status = 0u32;
    // SAFETY: a null keychain names the default keychain, and `status` is a
    // valid place for the one u32 the call writes.
    let result = unsafe { SecKeychainGetStatus(std::ptr::null(), &mut status) };
    result == 0 && status & UNLOCKED != 0
}

/// Whether the default keychain holds the entry, found by its attributes
/// alone: reading them never asks for the entry's secret.
fn exists(service: &str, account: &str) -> bool {
    let Ok(keychain) = SecKeychain::default_for_domain(SecPreferencesDomain::User) else {
        return false;
    };
    ItemSearchOptions::new()
        .keychains(&[keychain])
        .class(ItemClass::generic_password())
        .service(service)
        .account(account)
        .load_attributes(true)
        .limit(Limit::Max(1))
        .search()
        .is_ok_and(|found| !found.is_empty())
}
