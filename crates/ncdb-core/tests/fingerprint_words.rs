//! A fingerprint's words (RFC 0019, "R2. The fingerprint as words";
//! NOC-729): one word of the PGP word list per byte of the 32-byte digest,
//! the two-syllable list for the bytes at even offsets and the
//! three-syllable list for those at odd offsets. The list the core embeds is
//! the one committed beside the vectors with its SHA-256, and the vectors of
//! docs/rfc/vectors/0019/, which generate.py writes independently of this
//! crate, pin every word.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::fingerprint_words::{WORD_LIST, words};
use sha2::{Digest, Sha256};

const COMMITTED: &str = include_str!("../../../docs/rfc/vectors/0019/pgp-word-list.txt");
const COMMITTED_SHA256: &str =
    include_str!("../../../docs/rfc/vectors/0019/pgp-word-list.txt.sha256");
const EXAMPLE: &str = include_str!("../../../docs/rfc/vectors/0019/example.txt");
const DIGESTS: &str = include_str!("../../../docs/rfc/vectors/0019/digests.txt");

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn digest(text: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    bytes.try_into().unwrap()
}

#[test]
fn the_embedded_list_is_the_committed_one_with_its_sha256() {
    assert_eq!(WORD_LIST, COMMITTED);
    let (sum, file) = COMMITTED_SHA256.trim().split_once("  ").unwrap();
    assert_eq!(file, "pgp-word-list.txt");
    assert_eq!(hex(&Sha256::digest(WORD_LIST.as_bytes())), sum);
}

#[test]
fn the_list_holds_512_different_words_of_letters() {
    let list: Vec<&str> = WORD_LIST.lines().collect();
    assert_eq!(list.len(), 512);
    assert!(
        list.iter()
            .all(|word| word.chars().all(|c| c.is_ascii_alphabetic()))
    );
    let mut sorted = list.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 512);
}

#[test]
fn the_rfcs_example_reads_as_it_gives() {
    let (start, expected) = EXAMPLE.trim().split_once(": ").unwrap();
    assert_eq!(start, "e58294f2e9a22748");
    let mut bytes = [0u8; 32];
    bytes[..8].copy_from_slice(&digest(&format!("{start:0<64}"))[..8]);
    assert_eq!(
        words(&bytes)[..8].join(" "),
        "topmost Istanbul Pluto vagabond treadmill Pacific brackish dictator"
    );
    assert_eq!(words(&bytes)[..8].join(" "), expected);
}

#[test]
fn every_digest_of_the_vectors_reads_as_its_words() {
    let mut count = 0;
    for line in DIGESTS.lines() {
        let (bytes, expected) = line.split_once(": ").unwrap();
        let expected: Vec<&str> = expected.split(' ').collect();
        assert_eq!(words(&digest(bytes)).to_vec(), expected, "{bytes}");
        count += 1;
    }
    assert_eq!(count, 16, "every word of both lists once");
}

#[test]
fn a_byte_reads_from_the_list_of_its_offsets_parity() {
    let same = [0x00; 32];
    let read = words(&same);
    for (offset, word) in read.iter().enumerate() {
        let expected = if offset % 2 == 0 {
            "aardvark"
        } else {
            "adroitness"
        };
        assert_eq!(*word, expected, "offset {offset}");
    }
    assert_eq!(words(&[0xFF; 32])[..2], ["Zulu", "Yucatan"]);
}
