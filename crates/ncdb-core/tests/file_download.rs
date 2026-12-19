//! Loading a stored file (RFC 0022, "At the relay" and "On a member"): a
//! member checks every chunk of a download as it arrives, keeps only the
//! sealed bytes that verified, resumes a broken download from the first
//! chunk that did not verify, and reports a file whose size, header, id or
//! chunks fail as damaged.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_download::Download;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Damaged, Sealed};

const CHUNK: usize = sealed_file::CHUNK;
const SEALED_CHUNK: usize = CHUNK + sealed_file::CHUNK_OVERHEAD;
const HEADER: usize = sealed_file::HEADER_LEN;

fn key() -> FileKey {
    FileKey::from_bytes([0x42; 32])
}

fn file(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

fn seal_file(size: usize) -> (Vec<u8>, Sealed) {
    let file = file(size);
    let sealed = sealed_file::seal(&key(), &file).expect("below 1 GiB");
    (file, sealed)
}

/// Feeds `bytes` to `download` in pieces of `piece` bytes, and gives back
/// the sealed bytes and the file bytes it released.
fn feed(download: &mut Download, bytes: &[u8], piece: usize) -> (Vec<u8>, Vec<u8>) {
    let (mut kept, mut opened) = (Vec::new(), Vec::new());
    for piece in bytes.chunks(piece) {
        let verified = download.push(piece).expect("every chunk verifies");
        kept.extend_from_slice(&verified.sealed);
        opened.extend_from_slice(&verified.file);
    }
    (kept, opened)
}

#[test]
fn a_download_in_any_pieces_gives_the_file_and_the_sealed_bytes_to_keep() {
    for size in [0, 1, 1000, CHUNK, CHUNK + 1, 3 * CHUNK + 17] {
        let (file, sealed) = seal_file(size);
        for piece in [1, 7, 4096, SEALED_CHUNK, sealed.bytes.len()] {
            if piece == 1 && size > CHUNK {
                continue;
            }
            let mut download = Download::new(&key(), sealed.id, size as u64).expect("a size");
            let (kept, opened) = feed(&mut download, &sealed.bytes, piece);
            assert!(download.complete(), "size {size}, piece {piece}");
            assert_eq!(download.received(), sealed.bytes.len() as u64);
            download.finish().expect("the id matches");
            assert_eq!(kept, sealed.bytes, "size {size}, piece {piece}");
            assert_eq!(opened, file, "size {size}, piece {piece}");
        }
    }
}

#[test]
fn a_download_releases_nothing_of_a_chunk_before_it_has_arrived_whole() {
    let (_, sealed) = seal_file(2 * CHUNK);
    let mut download = Download::new(&key(), sealed.id, 2 * CHUNK as u64).expect("a size");
    let verified = download
        .push(&sealed.bytes[..HEADER + SEALED_CHUNK - 1])
        .expect("nothing fails yet");
    assert_eq!(verified.sealed, sealed.bytes[..HEADER].to_vec());
    assert!(verified.file.is_empty());
    assert_eq!(download.received(), HEADER as u64);
    assert!(!download.complete());

    let verified = download
        .push(&sealed.bytes[HEADER + SEALED_CHUNK - 1..HEADER + SEALED_CHUNK])
        .expect("chunk 0 verifies");
    assert_eq!(verified.sealed.len(), SEALED_CHUNK);
    assert_eq!(verified.file.len(), CHUNK);
    assert_eq!(download.received(), (HEADER + SEALED_CHUNK) as u64);
}

#[test]
fn a_broken_download_resumes_from_the_first_chunk_that_did_not_verify() {
    let size = 3 * CHUNK + 5;
    let (file, sealed) = seal_file(size);
    let mut first = Download::new(&key(), sealed.id, size as u64).expect("a size");
    let cut = HEADER + SEALED_CHUNK + 1000;
    let (kept, _) = feed(&mut first, &sealed.bytes[..cut], 4096);
    assert_eq!(first.received(), (HEADER + SEALED_CHUNK) as u64);

    // After a restart, the member pushes what its store kept, then asks the
    // relay for the rest from where the store ends.
    let mut resumed = Download::new(&key(), sealed.id, size as u64).expect("a size");
    let (again, mut opened) = feed(&mut resumed, &kept, 4096);
    assert_eq!(again, kept);
    let from = resumed.received() as usize;
    let (rest, more) = feed(&mut resumed, &sealed.bytes[from..], 4096);
    opened.extend_from_slice(&more);
    assert_eq!([kept, rest].concat(), sealed.bytes);
    assert_eq!(opened, file);
    resumed.finish().expect("the id matches");
}

#[test]
fn a_changed_byte_is_damage_at_its_chunk_and_releases_nothing_of_it() {
    let size = 2 * CHUNK + 1;
    let (_, sealed) = seal_file(size);
    let mut bytes = sealed.bytes.clone();
    bytes[HEADER + SEALED_CHUNK + 100] ^= 1;
    let mut download = Download::new(&key(), sealed.id, size as u64).expect("a size");
    let verified = download
        .push(&bytes[..HEADER + SEALED_CHUNK])
        .expect("chunk 0 verifies");
    assert_eq!(verified.file.len(), CHUNK);
    assert_eq!(
        download
            .push(&bytes[HEADER + SEALED_CHUNK..])
            .err()
            .map(|s| s.damaged),
        Some(Damaged::Chunk(1))
    );
}

#[test]
fn another_key_is_damage_at_the_first_chunk() {
    let (_, sealed) = seal_file(10);
    let other = FileKey::from_bytes([0x43; 32]);
    let mut download = Download::new(&other, sealed.id, 10).expect("a size");
    assert_eq!(
        download.push(&sealed.bytes).err().map(|s| s.damaged),
        Some(Damaged::Chunk(0))
    );
}

#[test]
fn a_header_not_of_this_format_is_damage() {
    let (_, sealed) = seal_file(10);
    let mut bytes = sealed.bytes.clone();
    bytes[16] = 2;
    let mut download = Download::new(&key(), sealed.id, 10).expect("a size");
    assert_eq!(
        download.push(&bytes).err().map(|s| s.damaged),
        Some(Damaged::Header)
    );
}

#[test]
fn bytes_beyond_the_sealed_size_are_damage() {
    let (_, sealed) = seal_file(10);
    let mut download = Download::new(&key(), sealed.id, 10).expect("a size");
    let bytes = [sealed.bytes.as_slice(), &[0]].concat();
    assert_eq!(
        download.push(&bytes).err().map(|s| s.damaged),
        Some(Damaged::Size)
    );
    // A reference whose size gives a shorter sealed file is the same damage.
    let (_, longer) = seal_file(CHUNK + 1);
    let mut download = Download::new(&key(), longer.id, CHUNK as u64).expect("a size");
    assert_eq!(
        download.push(&longer.bytes).err().map(|s| s.damaged),
        Some(Damaged::Size)
    );
}

#[test]
fn chunks_that_verify_under_another_id_are_damage_at_the_end() {
    // The same file under the same key, sealed twice, has other nonces and
    // so another id: each chunk verifies, the id does not.
    let (_, sealed) = seal_file(CHUNK + 1);
    let (_, other) = seal_file(CHUNK + 1);
    let mut download = Download::new(&key(), other.id, (CHUNK + 1) as u64).expect("a size");
    feed(&mut download, &sealed.bytes, 4096);
    assert!(download.complete());
    assert_eq!(download.finish().err(), Some(Damaged::Id));
}

#[test]
fn a_download_that_has_not_arrived_whole_does_not_finish() {
    let (_, sealed) = seal_file(CHUNK + 1);
    let mut download = Download::new(&key(), sealed.id, (CHUNK + 1) as u64).expect("a size");
    feed(&mut download, &sealed.bytes[..sealed.bytes.len() - 1], 4096);
    assert!(!download.complete());
    assert_eq!(download.finish().err(), Some(Damaged::Size));
}

#[test]
fn a_size_above_one_gib_is_damage_before_a_byte_arrives() {
    let (_, sealed) = seal_file(10);
    assert_eq!(
        Download::new(&key(), sealed.id, sealed_file::LARGEST + 1).err(),
        Some(Damaged::Size)
    );
}

#[test]
fn after_an_error_a_download_refuses_every_push_and_its_finish() {
    let (_, sealed) = seal_file(CHUNK + 1);
    let mut download = Download::new(&key(), sealed.id, (CHUNK + 1) as u64).expect("a size");
    let past = [sealed.bytes.as_slice(), &[0]].concat();
    assert_eq!(
        download.push(&past).err().map(|s| s.damaged),
        Some(Damaged::Size)
    );
    assert!(download.push(&sealed.bytes).is_err());
    assert!(download.finish().is_err());
}

#[test]
fn a_push_that_meets_damage_gives_the_chunks_that_verified_before_it() {
    let (file, sealed) = seal_file(3 * CHUNK);
    let mut bytes = sealed.bytes.clone();
    bytes[HEADER + SEALED_CHUNK + 7] ^= 1;
    let mut download = Download::new(&key(), sealed.id, (3 * CHUNK) as u64).expect("a size");
    let stopped = download.push(&bytes).err().expect("chunk 1 fails");
    assert_eq!(stopped.damaged, Damaged::Chunk(1));
    assert_eq!(
        stopped.verified.sealed,
        sealed.bytes[..HEADER + SEALED_CHUNK].to_vec()
    );
    assert_eq!(*stopped.verified.file, file[..CHUNK].to_vec());
    assert_eq!(download.received(), (HEADER + SEALED_CHUNK) as u64);
}
