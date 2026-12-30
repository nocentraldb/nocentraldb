//! The macOS keychain's own signals beside a refused read (RFC 0003, "The
//! member key", "A build the keystore keeps out"; NOC-988): whether the read
//! was refused, whether the keychain is unlocked, and whether it holds the
//! entry. Both checks look at the user's default keychain, the one
//! `apple-native-keyring-store` keeps the entry in.

use std::ffi::c_void;

use core_foundation::base::TCFType;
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
    /// The status of `keychain`.
    fn SecKeychainGetStatus(keychain: *const c_void, status: *mut u32) -> i32;
}

/// What the keychain reports beside `error`, when `error` is a read it
/// refused; `None` for any other failure. `unlocked_before` is the
/// keychain's state read just before the read: the keychain counts as
/// unlocked only when it was unlocked before and after, so one that locks in
/// between is not taken for a refusal. The entry is looked for only in an
/// unlocked keychain, where looking never asks the person anything.
pub(crate) fn refusal(
    service: &str,
    account: &str,
    unlocked_before: bool,
    error: &KeyringError,
) -> Option<Refusal> {
    if !refuses(code(error)?) {
        return None;
    }
    let unlocked = unlocked_before && unlocked();
    Some(Refusal {
        unlocked,
        exists: unlocked && exists(service, account),
    })
}

/// The status code of a failure the keychain reported.
pub(crate) fn code(error: &KeyringError) -> Option<i32> {
    let KeyringError::PlatformFailure(failure) = error else {
        return None;
    };
    Some(
        failure
            .downcast_ref::<security_framework::base::Error>()?
            .code(),
    )
}

/// Whether `code` says the keychain refused the read to this build.
fn refuses(code: i32) -> bool {
    matches!(code, AUTH_FAILED | INTERACTION_NOT_ALLOWED | USER_CANCELED)
}

/// The keychain the store keeps the entry in.
fn keychain() -> Option<SecKeychain> {
    SecKeychain::default_for_domain(SecPreferencesDomain::User).ok()
}

/// Whether the keychain the store uses reports itself unlocked.
pub(crate) fn unlocked() -> bool {
    let Some(keychain) = keychain() else {
        return false;
    };
    let mut status = 0u32;
    // SAFETY: `keychain` is a live keychain reference for the whole call,
    // and `status` is a valid place for the one u32 the call writes.
    let result =
        unsafe { SecKeychainGetStatus(keychain.as_concrete_TypeRef().cast(), &mut status) };
    result == 0 && status & UNLOCKED != 0
}

/// Whether the keychain the store uses holds the entry, found by its
/// attributes alone: reading them never asks for the entry's secret.
fn exists(service: &str, account: &str) -> bool {
    let Some(keychain) = keychain() else {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(code: i32) -> KeyringError {
        KeyringError::PlatformFailure(Box::new(security_framework::base::Error::from_code(code)))
    }

    /// A person who denies or cancels the prompt, and a keychain that
    /// cannot show one, refuse the read; CI with prompts off shows only the
    /// last of the three.
    #[test]
    fn a_denied_cancelled_or_unasked_read_is_a_refusal() {
        for code in [AUTH_FAILED, INTERACTION_NOT_ALLOWED, USER_CANCELED] {
            assert_eq!(super::code(&failure(code)), Some(code));
            assert!(refuses(code), "{code}");
        }
    }

    #[test]
    fn any_other_failure_is_no_refusal() {
        // errSecItemNotFound, and errSecNoSuchKeychain.
        for code in [-25300, -25294] {
            assert!(!refuses(code), "{code}");
            assert_eq!(
                refusal("nocentraldb", "/a/database", true, &failure(code)),
                None
            );
        }
        let other = KeyringError::NoStorageAccess("refused".into());
        assert_eq!(refusal("nocentraldb", "/a/database", true, &other), None);
    }

    #[test]
    fn a_keychain_locked_before_the_read_is_no_denial() {
        let refusal = refusal(
            "nocentraldb",
            "/a/database",
            false,
            &failure(INTERACTION_NOT_ALLOWED),
        )
        .unwrap();

        assert!(!refusal.unlocked);
        assert!(!refusal.exists, "a locked keychain is not searched");
    }
}
