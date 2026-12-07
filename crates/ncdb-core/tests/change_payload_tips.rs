//! The short decode of a payload, of only its clock and dependencies
//! (NOC-855): it rejects what the full decode rejects, with the same
//! error, and reads what the full decode reads.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::cbor;
use ncdb_core::change::{Payload, PayloadTips};

/// `{1: 1, 2: 5, 3: [], 4: []}`.
const VALID: &[u8] = &[0xa4, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x80];

/// Payload maps the full decode rejects, each with what is wrong.
const REJECTED: &[(&str, &[u8])] = &[
    ("no key 1", &[0xa3, 0x02, 0x05, 0x03, 0x80, 0x04, 0x80]),
    ("no key 4", &[0xa3, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80]),
    (
        "key 1 not unsigned",
        &[0xa4, 0x01, 0x61, 0x61, 0x02, 0x05, 0x03, 0x80, 0x04, 0x80],
    ),
    (
        "key 4 not an array",
        &[0xa4, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x01],
    ),
    (
        "keys out of order",
        &[0xa4, 0x02, 0x05, 0x01, 0x01, 0x03, 0x80, 0x04, 0x80],
    ),
    (
        "key 2 twice",
        &[
            0xa5, 0x01, 0x01, 0x02, 0x05, 0x02, 0x06, 0x03, 0x80, 0x04, 0x80,
        ],
    ),
    (
        "trailing bytes",
        &[0xa4, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x80, 0x00],
    ),
    (
        "key 5 not bytes",
        &[
            0xa5, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x80, 0x05, 0x01,
        ],
    ),
    (
        "a value's head not canonical",
        &[0xa4, 0x01, 0x01, 0x02, 0x18, 0x05, 0x03, 0x80, 0x04, 0x80],
    ),
    (
        "the map's head not canonical",
        &[0xb8, 0x04, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x80],
    ),
    (
        "key 4's head not canonical",
        &[0xa4, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x98, 0x00],
    ),
    (
        "an item of key 4 not well-formed",
        &[0xa4, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x81, 0xff],
    ),
];

#[test]
fn the_short_decode_reads_what_the_full_decode_reads() {
    let full = Payload::decode(VALID).unwrap();
    let tips = PayloadTips::decode(VALID).unwrap();
    assert_eq!(tips, PayloadTips::from(full));
}

/// `{1: 1, 2: 5, 3: [], 4: [item]}` with an item of arrays nested one
/// level deeper than the full decode allows: key 4's items sit at depth 5,
/// and nothing may nest deeper than [`cbor::MAX_DEPTH`].
fn nested_too_deep() -> Vec<u8> {
    let levels = cbor::MAX_DEPTH - 5 + 2;
    let mut bytes = vec![0xa4, 0x01, 0x01, 0x02, 0x05, 0x03, 0x80, 0x04, 0x81];
    bytes.extend(std::iter::repeat_n(0x81, levels - 1));
    bytes.push(0x80);
    bytes
}

#[test]
fn the_short_decode_rejects_what_the_full_decode_rejects() {
    let too_deep = nested_too_deep();
    let rejected = REJECTED
        .iter()
        .copied()
        .chain([("an item of key 4 nested too deep", too_deep.as_slice())]);
    for (what, bytes) in rejected {
        let full = Payload::decode(bytes).map(PayloadTips::from);
        assert!(full.is_err(), "the full decode reads {what}");
        assert_eq!(PayloadTips::decode(bytes), full, "{what}");
    }
}
