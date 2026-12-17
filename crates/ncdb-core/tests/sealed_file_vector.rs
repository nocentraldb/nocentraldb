//! The sealed file of a stored file (RFC 0003, "Sealed file"; RFC 0022,
//! "Format of a sealed file"), against the vectors
//! docs/rfc/vectors/0022/generate.py writes with PyNaCl, cryptography and
//! hashlib, independently of this crate, and which the NOC-847 spike sealed
//! again with @noble/ciphers and WebCrypto in a browser.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Layout};
use serde_json::Value;

const VECTORS: [&str; 5] = [
    include_str!("../../../docs/rfc/vectors/0022/0.json"),
    include_str!("../../../docs/rfc/vectors/0022/1.json"),
    include_str!("../../../docs/rfc/vectors/0022/65536.json"),
    include_str!("../../../docs/rfc/vectors/0022/65537.json"),
    include_str!("../../../docs/rfc/vectors/0022/9000000.json"),
];

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn array<const N: usize>(text: &str) -> [u8; N] {
    hex(text).try_into().unwrap()
}

/// The vector's file: byte i is (31 i + 7) mod 256.
fn plaintext(size: usize) -> Vec<u8> {
    (0..size).map(|i| ((31 * i + 7) % 256) as u8).collect()
}

/// The vector's nonce of chunk i: the first 24 bytes of SHA-256 of
/// "noc-847 nonce <i>". The vectors draw it this way only to be
/// reproducible; a member draws every nonce at random.
fn nonce(index: u64) -> [u8; 24] {
    let digest = sha256(format!("noc-847 nonce {index}").as_bytes());
    digest[..24].try_into().unwrap()
}

/// SHA-256 through the file id's part hasher: a part of less than 8 MiB is
/// hashed as it is.
fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = sealed_file::IdHasher::new();
    hasher.update(bytes);
    hasher.finish().1[0]
}

fn vectors() -> impl Iterator<Item = Value> {
    VECTORS
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
}

fn field<'a>(vector: &'a Value, name: &str) -> &'a Value {
    &vector[name]
}

fn number(vector: &Value, name: &str) -> u64 {
    field(vector, name).as_u64().unwrap()
}

fn text<'a>(vector: &'a Value, name: &str) -> &'a str {
    field(vector, name).as_str().unwrap()
}

#[test]
fn the_layout_of_each_vector_has_its_padded_size_chunks_and_sealed_size() {
    for vector in vectors() {
        let size = number(&vector, "size");
        let layout = Layout::of(size).unwrap();
        assert_eq!(layout.padded(), number(&vector, "padded"), "size {size}");
        assert_eq!(layout.chunks(), number(&vector, "chunks"), "size {size}");
        assert_eq!(
            layout.sealed_size(),
            number(&vector, "sealedSize"),
            "size {size}"
        );
        assert_eq!(
            layout.parts(),
            field(&vector, "partHashes").as_array().unwrap().len() as u64,
            "size {size}"
        );
    }
}

#[test]
fn the_header_is_the_vectors_header() {
    for vector in vectors() {
        assert_eq!(to_hex(&sealed_file::header()), text(&vector, "header"));
    }
}

#[test]
fn sealing_each_vector_gives_its_bytes_its_part_hashes_and_its_file_id() {
    for vector in vectors() {
        let size = number(&vector, "size");
        let key = FileKey::from_bytes(array(text(&vector, "fileKey")));
        let sealed = sealed_file::seal_with_nonces(&key, &plaintext(size as usize), nonce).unwrap();

        assert_eq!(sealed.bytes.len() as u64, number(&vector, "sealedSize"));
        let header = sealed_file::HEADER_LEN;
        let chunk0 = to_hex(&sealed.bytes[header..]);
        let want = text(&vector, "chunk0");
        assert_eq!(&chunk0[..want.len()], want, "chunk 0 of size {size}");
        assert_eq!(
            to_hex(&sealed.bytes[sealed.bytes.len() - 16..]),
            text(&vector, "lastChunkTag"),
            "the last tag of size {size}"
        );

        let parts: Vec<String> = field(&vector, "partHashes")
            .as_array()
            .unwrap()
            .iter()
            .map(|part| part.as_str().unwrap().to_owned())
            .collect();
        if parts.len() == 1 {
            assert_eq!(parts[0], text(&vector, "sealedSha256"));
        }
        let mut hasher = sealed_file::IdHasher::new();
        hasher.update(&sealed.bytes);
        let (id, hashes) = hasher.finish();
        let hashes: Vec<String> = hashes.iter().map(|h| to_hex(h)).collect();
        assert_eq!(hashes, parts, "the part hashes of size {size}");
        assert_eq!(to_hex(&id.0), text(&vector, "fileId"), "size {size}");
        assert_eq!(sealed.id, id, "seal's file id of size {size}");
    }
}

#[test]
fn the_file_id_follows_from_the_part_hashes_alone() {
    for vector in vectors() {
        let parts: Vec<[u8; 32]> = field(&vector, "partHashes")
            .as_array()
            .unwrap()
            .iter()
            .map(|part| array(part.as_str().unwrap()))
            .collect();
        assert_eq!(
            to_hex(&sealed_file::file_id(&parts).0),
            text(&vector, "fileId")
        );
    }
}

#[test]
fn each_vector_opens_to_its_file() {
    for vector in vectors() {
        let size = number(&vector, "size");
        let key = FileKey::from_bytes(array(text(&vector, "fileKey")));
        let file = plaintext(size as usize);
        let sealed = sealed_file::seal_with_nonces(&key, &file, nonce).unwrap();
        let id = sealed_file::FileId(array(text(&vector, "fileId")));
        let opened = sealed_file::open(&key, id, size, &sealed.bytes).unwrap();
        assert_eq!(*opened, file, "size {size}");
    }
}
