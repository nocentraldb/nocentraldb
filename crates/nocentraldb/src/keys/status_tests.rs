//! The message of a keystore failure on macOS names the keychain's status
//! code and whether the entry was read, written or removed (NOC-1081), so
//! a person, and we, can tell what failed. The status comes in beside the
//! error, so the message is tested on every platform; the store reads it
//! from the keychain's error on macOS only.

use keyring_core::Error as KeyringError;

use super::store::{self, Access};

/// The status the keychain reported in the case NOC-1081 was opened for,
/// `CSSMERR_CSP_INTERNAL_ERROR`.
const STATUS: i32 = -2147416063;

fn platform_failure() -> KeyringError {
    KeyringError::PlatformFailure(Box::new(std::io::Error::other("a failure")))
}

#[test]
fn a_platform_failure_with_a_status_names_the_status_and_the_access() {
    let cases = [
        (Access::Read, "reading"),
        (Access::Write, "writing"),
        (Access::Remove, "removing"),
    ];
    for (access, verb) in cases {
        let why = store::kind(&platform_failure(), access, Some(STATUS));
        assert_eq!(
            why,
            format!("the keychain failed {verb} the entry, with status {STATUS}")
        );
    }
}

#[test]
fn a_platform_failure_without_a_status_reads_as_before() {
    let why = store::kind(&platform_failure(), Access::Read, None);
    assert_eq!(why, crate::texts::part::KEYSTORE_PLATFORM_FAILED);
}

#[test]
fn the_message_holds_nothing_of_the_error_but_its_status() {
    let error = store::unavailable(platform_failure(), Access::Write);
    assert_eq!(error.code(), crate::ErrorCode::KeyStoreUnavailable);
    assert!(!error.to_string().contains("a failure"), "{error}");
}
