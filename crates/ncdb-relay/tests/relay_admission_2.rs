//! RFC 0015, "The admission", version 2: an admission that also limits the
//! identity's stored file bytes with key 6. The relay accepts both
//! versions and records version 2's `fileBytes`; a version 2 without its
//! key 6 is `malformed` (Carsten, 2026-12-07, NOC-865), and so is the
//! vector `admission-2-no-file-bytes` of docs/rfc/vectors/0015/.

mod support;

use std::collections::BTreeSet;

use ed25519_dalek::SigningKey;
use ncdb_core::admission::Admission;
use ncdb_relay::conformance::block_on;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::RelayStore;
use ncdb_relay::{ErrorCode, Relay};
use support::{TempDir, config};

const NO_FILE_BYTES_HEX: &str =
    include_str!("../../../docs/rfc/vectors/0015/admission-2-no-file-bytes.hex");
const ADMISSION_2_HEX: &str = include_str!("../../../docs/rfc/vectors/0015/admission-2.hex");

/// The vectors' relay id, 0x00 to 0x0f.
fn relay_id() -> Vec<u8> {
    (0..16).collect()
}

/// The relay's clock stands at this second (support::config).
const NOW: u64 = 1_700_000_000;
const IDENTITY: [u8; 32] = [0x49; 32];

/// The vectors' admission key, secret 32 bytes 0x5a.
fn admission_key() -> SigningKey {
    SigningKey::from_bytes(&[0x5a; 32])
}

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn admitting() -> (Relay<SqliteStore>, TempDir) {
    let dir = TempDir::new();
    let mut config = config();
    config.admission_keys = BTreeSet::from([admission_key().verifying_key().to_bytes()]);
    (Relay::new(dir.store(), config), dir)
}

fn admit(relay: &Relay<SqliteStore>, bytes: &[u8]) -> Result<(), ErrorCode> {
    block_on(relay.admit(&relay_id(), bytes))
}

#[test]
fn a_version_2_without_its_file_bytes_is_malformed() {
    let (relay, _dir) = admitting();
    assert_eq!(
        admit(&relay, &hex(NO_FILE_BYTES_HEX)),
        Err(ErrorCode::Malformed)
    );
}

#[test]
fn the_vector_of_version_2_is_taken_with_its_file_bytes() {
    // The vector lapses in 2027, after the relay's clock.
    let (relay, _dir) = admitting();
    let vector = Admission::decode(&hex(ADMISSION_2_HEX)).unwrap();
    assert_eq!(admit(&relay, &hex(ADMISSION_2_HEX)), Ok(()));
    let record = block_on(relay.store().admission(vector.identity))
        .unwrap()
        .unwrap();
    assert_eq!(record.spaces, 20);
    assert_eq!(record.file_bytes, Some(10 << 30));
}

/// A version 1 leaves the stored file limit as it is, and a version 2
/// replaces it (Carsten, 2026-12-19, NOC-1002).
#[test]
fn a_version_1_after_a_version_2_keeps_the_limit_and_a_version_2_replaces_it() {
    let (relay, _dir) = admitting();
    let key = admission_key();
    let limited = Admission::sign_with_file_bytes(&key, relay_id(), IDENTITY, NOW + 60, 3, 1 << 20);
    admit(&relay, &limited.encode()).unwrap();
    let record = block_on(relay.store().admission(IDENTITY))
        .unwrap()
        .unwrap();
    assert_eq!(record.file_bytes, Some(1 << 20));

    let renewed = Admission::sign(&key, relay_id(), IDENTITY, NOW + 120, 4);
    admit(&relay, &renewed.encode()).unwrap();
    let record = block_on(relay.store().admission(IDENTITY))
        .unwrap()
        .unwrap();
    assert_eq!((record.until, record.spaces), (NOW + 120, 4));
    assert_eq!(record.file_bytes, Some(1 << 20));

    let lower = Admission::sign_with_file_bytes(&key, relay_id(), IDENTITY, NOW + 120, 4, 1 << 10);
    admit(&relay, &lower.encode()).unwrap();
    let record = block_on(relay.store().admission(IDENTITY))
        .unwrap()
        .unwrap();
    assert_eq!(record.file_bytes, Some(1 << 10));
}

#[test]
fn a_version_2_by_a_key_the_relay_does_not_configure_is_not_allowed() {
    let (relay, _dir) = admitting();
    let stranger = SigningKey::from_bytes(&[0x5b; 32]);
    let other =
        Admission::sign_with_file_bytes(&stranger, relay_id(), IDENTITY, NOW + 60, 3, 1 << 20);
    assert_eq!(admit(&relay, &other.encode()), Err(ErrorCode::NotAllowed));
    // Nor is a version 2 without file bytes that a stranger signed: the
    // relay cannot tell it from any other admission it does not take.
    let mut stripped = other.clone();
    stripped.file_bytes = None;
    assert_eq!(
        admit(&relay, &stripped.encode()),
        Err(ErrorCode::NotAllowed)
    );
}
