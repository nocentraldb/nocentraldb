//! The admission of RFC 0015, version 2 ("The admission": "Version 2
//! carries a file limit"), against the vectors of docs/rfc/vectors/0015/
//! named `-2`, which generate_v2.py writes with cbor2, hashlib and
//! cryptography's Ed25519, independently of this crate.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ed25519_dalek::SigningKey;
use ncdb_core::admission::{Admission, PREFIX, PREFIX_2, ReadError};
use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::keys::RecoveryKey;

const ADMISSION_HEX: &str = include_str!("../../../docs/rfc/vectors/0015/admission-2.hex");
const ADMISSION_TEXT: &str = include_str!("../../../docs/rfc/vectors/0015/admission-2.txt");
const NO_FILE_BYTES_HEX: &str =
    include_str!("../../../docs/rfc/vectors/0015/admission-2-no-file-bytes.hex");
const NO_FILE_BYTES_TEXT: &str =
    include_str!("../../../docs/rfc/vectors/0015/admission-2-no-file-bytes.txt");
const V1_HEX: &str = include_str!("../../../docs/rfc/vectors/0015/admission.hex");
const FIELDS: &str = include_str!("../../../docs/rfc/vectors/0015/fields-2.txt");

const UNTIL: u64 = 1_798_761_600;
const FILE_BYTES: u64 = 10 * 1024 * 1024 * 1024;

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// A field of fields-2.txt, by name.
fn field(name: &str) -> Vec<u8> {
    let line = FIELDS
        .lines()
        .find(|line| line.split(": ").next() == Some(name))
        .unwrap_or_else(|| panic!("fields-2.txt has no {name}"));
    hex(line.split(": ").nth(1).unwrap())
}

fn admission_key() -> SigningKey {
    SigningKey::from_bytes(&[0x5a; 32])
}

fn relay_id() -> Vec<u8> {
    (0..16).collect()
}

fn recovery_key() -> [u8; 32] {
    RecoveryKey::from_code(&std::array::from_fn(|i| 0xa0 + i as u8)).public()
}

fn public() -> [u8; 32] {
    admission_key().verifying_key().to_bytes()
}

/// The vector's map with one entry changed.
fn changed(key: u64, value: Value) -> Vec<u8> {
    let Value::Map(mut map) = cbor::decode(&hex(ADMISSION_HEX)).unwrap() else {
        panic!("an admission is a map");
    };
    map.insert(Key::Unsigned(key), value);
    cbor::encode(&Value::Map(map))
}

#[test]
fn the_inputs_are_the_vectors() {
    assert_eq!(Admission::CONTEXT_2, b"nocentraldb/relay-admission-2");
    assert_eq!(PREFIX_2, "ncdb-admit-2:");
    assert_eq!(public().to_vec(), field("admission key"));
    assert_eq!(relay_id(), field("relay id"));
    assert_eq!(recovery_key().to_vec(), field("recovery key"));
    assert_eq!(FILE_BYTES.to_be_bytes().to_vec(), field("file bytes"));
}

#[test]
fn an_admission_with_a_file_limit_signed_here_equals_the_vector() {
    let admission = Admission::sign_with_file_bytes(
        &admission_key(),
        relay_id(),
        recovery_key(),
        UNTIL,
        20,
        FILE_BYTES,
    );
    assert_eq!(admission.version(), 2);
    assert_eq!(admission.digest().to_vec(), field("digest"));
    assert_eq!(admission.encode(), hex(ADMISSION_HEX));
    assert_eq!(admission.to_string(), ADMISSION_TEXT.trim());
}

#[test]
fn the_vector_decodes_with_its_file_limit_and_verifies() {
    let admission = Admission::decode(&hex(ADMISSION_HEX)).unwrap();
    assert_eq!(admission.version(), 2);
    assert_eq!(admission.identity, recovery_key());
    assert_eq!(admission.spaces, 20);
    assert_eq!(admission.file_bytes, Some(FILE_BYTES));
    assert!(admission.verify(&public()));
    assert_eq!(admission.encode(), hex(ADMISSION_HEX));
}

#[test]
fn the_text_reads_as_the_bytes() {
    let admission: Admission = ADMISSION_TEXT.trim().parse().unwrap();
    assert_eq!(admission.encode(), hex(ADMISSION_HEX));
}

#[test]
fn a_version_1_admission_has_no_file_limit() {
    let admission = Admission::decode(&hex(V1_HEX)).unwrap();
    assert_eq!(admission.version(), 1);
    assert_eq!(admission.file_bytes, None);
}

#[test]
fn a_changed_file_limit_breaks_the_signature() {
    let admission = Admission::decode(&changed(6, Value::Unsigned(FILE_BYTES + 1))).unwrap();
    assert!(!admission.verify(&public()));
}

#[test]
fn a_file_limit_of_the_wrong_type_is_refused() {
    assert!(Admission::decode(&changed(6, Value::Bytes(vec![0; 8]))).is_err());
    assert!(Admission::decode(&changed(7, Value::Unsigned(1))).is_err());
}

/// A signature of one version never verifies as the other's: the map
/// without key 6, signed under version 2's context, does not verify as
/// version 1.
#[test]
fn a_version_2_signature_never_verifies_as_version_1() {
    let admission = Admission::decode(&hex(NO_FILE_BYTES_HEX)).unwrap();
    assert_eq!(admission.version(), 1);
    assert!(!admission.verify(&public()));
    assert!(admission.signed_as_version_2(&public()));
    assert_eq!(
        admission.digest_as_version_2().to_vec(),
        field("digest without file bytes")
    );
}

#[test]
fn a_version_1_admission_is_not_signed_as_version_2() {
    let admission = Admission::decode(&hex(V1_HEX)).unwrap();
    assert!(admission.verify(&public()));
    assert!(!admission.signed_as_version_2(&public()));
}

/// Key 6 is required in version 2 (Carsten, 2026-12-07, NOC-865), and
/// version 1 has no key 6: the text's prefix and the map must agree.
#[test]
fn a_text_whose_prefix_and_map_disagree_is_refused() {
    assert_eq!(
        NO_FILE_BYTES_TEXT.trim().parse::<Admission>(),
        Err(ReadError::Map)
    );
    let body = ADMISSION_TEXT.trim().strip_prefix(PREFIX_2).unwrap();
    assert_eq!(
        format!("{PREFIX}{body}").parse::<Admission>(),
        Err(ReadError::Map)
    );
}

#[test]
fn its_debug_output_shows_the_file_limit_and_no_signature() {
    let admission = Admission::decode(&hex(ADMISSION_HEX)).unwrap();
    let shown = format!("{admission:?}");
    assert!(
        shown.contains(&format!("file_bytes: Some({FILE_BYTES})")),
        "{shown}"
    );
    assert!(!shown.contains("signature"), "{shown}");
}
