//! Sealing a stored file as it is read (RFC 0022, "How a stored file is
//! sealed" and "On a member"): a member seals a file of up to 1 GiB chunk
//! by chunk, from a reader or a browser's Blob, without holding it whole,
//! and gets the same sealed file and id as sealing it in memory.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_sealer::{Length, Sealer};
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, TooLarge};

const CHUNK: usize = sealed_file::CHUNK;

fn key() -> FileKey {
    FileKey::from_bytes([0x42; 32])
}

fn file(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn nonce(index: u64) -> [u8; 24] {
    let mut nonce = [0x5a; 24];
    nonce[..8].copy_from_slice(&index.to_be_bytes());
    nonce
}

#[test]
fn sealing_in_any_pieces_gives_what_sealing_in_memory_gives() {
    for size in [
        0,
        1,
        9,
        CHUNK - 1,
        CHUNK,
        CHUNK + 1,
        3 * CHUNK + 17,
        9 * CHUNK,
    ] {
        let file = file(size);
        let whole = sealed_file::seal_with_nonces(&key(), &file, nonce).expect("below 1 GiB");
        for piece in [1, 1000, CHUNK, CHUNK + 3, size.max(1)] {
            if piece == 1 && size > CHUNK {
                continue;
            }
            let mut sealer = Sealer::with_nonces(&key(), size as u64, nonce).expect("below 1 GiB");
            let mut bytes = Vec::new();
            for piece in file.chunks(piece) {
                bytes.extend_from_slice(&sealer.push(piece).expect("within the size"));
            }
            let (tail, id) = sealer.finish().expect("every byte arrived");
            bytes.extend_from_slice(&tail);
            assert_eq!(bytes, whole.bytes, "size {size}, piece {piece}");
            assert_eq!(id, whole.id, "size {size}, piece {piece}");
        }
    }
}

#[test]
fn a_sealed_stream_opens_to_the_file() {
    let file = file(2 * CHUNK + 5);
    let mut sealer = Sealer::new(&key(), file.len() as u64).expect("below 1 GiB");
    let mut bytes = sealer.push(&file).expect("within the size");
    let (tail, id) = sealer.finish().expect("every byte arrived");
    bytes.extend_from_slice(&tail);
    let opened = sealed_file::open(&key(), id, file.len() as u64, &bytes).expect("it opens");
    assert_eq!(*opened, file);
}

#[test]
fn a_sealer_hands_out_each_chunk_once_it_is_whole() {
    let file = file(3 * CHUNK);
    let mut sealer = Sealer::new(&key(), file.len() as u64).expect("below 1 GiB");
    let first = sealer.push(&file[..CHUNK - 1]).expect("within the size");
    assert_eq!(first.len(), sealed_file::HEADER_LEN);
    let second = sealer
        .push(&file[CHUNK - 1..CHUNK])
        .expect("within the size");
    assert_eq!(second.len(), CHUNK + sealed_file::CHUNK_OVERHEAD);
}

#[test]
fn more_bytes_than_the_size_are_refused() {
    let mut sealer = Sealer::new(&key(), 10).expect("below 1 GiB");
    assert_eq!(sealer.push(&file(11)).err(), Some(Length));
}

#[test]
fn fewer_bytes_than_the_size_do_not_finish() {
    let mut sealer = Sealer::new(&key(), 10).expect("below 1 GiB");
    sealer.push(&file(9)).expect("within the size");
    assert_eq!(sealer.finish().err(), Some(Length));
}

#[test]
fn a_size_above_one_gib_is_refused_before_a_byte_is_sealed() {
    assert_eq!(
        Sealer::new(&key(), sealed_file::LARGEST + 1).err(),
        Some(TooLarge)
    );
}

#[test]
fn an_empty_piece_before_the_first_bytes_gives_the_header_once() {
    let file = file(10);
    let whole = sealed_file::seal_with_nonces(&key(), &file, nonce).expect("below 1 GiB");
    let mut sealer = Sealer::with_nonces(&key(), 10, nonce).expect("below 1 GiB");
    let mut bytes = sealer.push(&[]).expect("within the size");
    bytes.extend_from_slice(&sealer.push(&[]).expect("within the size"));
    bytes.extend_from_slice(&sealer.push(&file).expect("within the size"));
    let (tail, id) = sealer.finish().expect("every byte arrived");
    bytes.extend_from_slice(&tail);
    assert_eq!(bytes, whole.bytes);
    assert_eq!(id, whole.id);
}
