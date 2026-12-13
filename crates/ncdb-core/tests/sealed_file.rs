//! The sealed file's rules beyond its vectors (RFC 0003, "Sealed file";
//! RFC 0022, "Padding" and "Format of a sealed file"): the Padmé rule, the
//! largest file, the layout of chunks and parts, and that a member opens a
//! sealed file only when its size, header, id and every chunk check.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Damaged, FileId, Layout};

const CHUNK: usize = sealed_file::CHUNK;
const SEALED_CHUNK: usize = CHUNK + 40;
const HEADER: usize = sealed_file::HEADER_LEN;

fn key() -> FileKey {
    FileKey::from_bytes([0x42; 32])
}

fn file(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// The id of these sealed bytes, as the relay would compute it from its
/// parts' checksums.
fn id_of(bytes: &[u8]) -> FileId {
    let mut hasher = sealed_file::IdHasher::new();
    hasher.update(bytes);
    hasher.finish().0
}

#[test]
fn padme_keeps_the_top_bits_and_rounds_the_rest_up() {
    // The values RFC 0022's vectors and the Padmé paper give.
    for (size, padded) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (9, 10),
        (65_536, 65_536),
        (65_537, 67_584),
        (9_000_000, 9_175_040),
        (1 << 30, 1 << 30),
    ] {
        assert_eq!(sealed_file::padme(size), padded, "size {size}");
    }
}

#[test]
fn padme_pads_at_most_twelve_percent() {
    let mut size = 1u64;
    while size <= sealed_file::LARGEST {
        for n in [size, size + 1, size * 3 / 2, size * 2 - 1] {
            let padded = sealed_file::padme(n);
            assert!(padded >= n, "size {n}");
            assert!((padded - n) * 100 <= n * 12, "size {n} pads to {padded}");
        }
        size *= 2;
    }
}

#[test]
fn the_largest_file_is_1_gib_and_its_sealed_file_has_129_parts() {
    let largest = Layout::of(sealed_file::LARGEST).unwrap();
    assert_eq!(sealed_file::LARGEST, 1_073_741_824);
    assert_eq!(largest.chunks(), 16_384);
    assert_eq!(largest.sealed_size(), 25 + (1 << 30) + 16_384 * 40);
    assert_eq!(largest.parts(), 129);
    assert_eq!(sealed_file::largest_sealed_size(), largest.sealed_size());
    assert_eq!(Layout::of(sealed_file::LARGEST + 1), None);
}

#[test]
fn a_file_above_1_gib_has_no_layout() {
    // `seal` takes its layout from `Layout::of`, and refuses a file with
    // none before a byte is sealed.
    assert_eq!(Layout::of(u64::MAX), None);
}

#[test]
fn an_empty_file_is_one_empty_last_chunk() {
    let layout = Layout::of(0).unwrap();
    assert_eq!(layout.chunks(), 1);
    assert_eq!(layout.chunk_len(0), 0);
    assert!(layout.is_last(0));
    assert_eq!(layout.sealed_size(), (HEADER + 40) as u64);
    let sealed = sealed_file::seal(&key(), &[]).unwrap();
    assert_eq!(sealed.bytes.len(), HEADER + 40);
    let opened = sealed_file::open(&key(), sealed.id, 0, &sealed.bytes).unwrap();
    assert!(opened.is_empty());
}

#[test]
fn the_layout_names_where_each_chunk_lies_in_the_sealed_file() {
    let layout = Layout::of(65_537).unwrap();
    assert_eq!(layout.chunks(), 2);
    assert_eq!(layout.chunk_len(0), CHUNK);
    assert_eq!(layout.chunk_len(1), 67_584 - CHUNK);
    assert!(!layout.is_last(0));
    assert!(layout.is_last(1));
    assert_eq!(layout.chunk_start(0), HEADER as u64);
    assert_eq!(layout.chunk_start(1), (HEADER + SEALED_CHUNK) as u64);
}

#[test]
fn two_seals_of_one_file_draw_different_nonces_and_both_open() {
    let bytes = file(70_000);
    let one = sealed_file::seal(&key(), &bytes).unwrap();
    let two = sealed_file::seal(&key(), &bytes).unwrap();
    assert_ne!(one.bytes, two.bytes);
    assert_ne!(one.id, two.id);
    for sealed in [one, two] {
        let opened = sealed_file::open(&key(), sealed.id, 70_000, &sealed.bytes).unwrap();
        assert_eq!(*opened, bytes);
    }
}

#[test]
fn the_id_is_the_same_however_the_bytes_arrive() {
    let sealed = sealed_file::seal(&key(), &file(9_000_000)).unwrap();
    let mut hasher = sealed_file::IdHasher::new();
    for piece in sealed.bytes.chunks(1_000_003) {
        hasher.update(piece);
    }
    let (id, parts) = hasher.finish();
    assert_eq!(id, sealed.id);
    assert_eq!(parts.len(), 2);
    assert_eq!(sealed_file::file_id(&parts), sealed.id);
}

#[test]
fn a_changed_byte_damages_the_chunk_it_lies_in() {
    let bytes = file(200_000);
    let sealed = sealed_file::seal(&key(), &bytes).unwrap();
    for (offset, chunk) in [
        (HEADER + 30, 0),
        (HEADER + SEALED_CHUNK + 5, 1),
        (sealed.bytes.len() - 1, 3),
    ] {
        let mut changed = sealed.bytes.clone();
        changed[offset] ^= 1;
        let id = id_of(&changed);
        assert_eq!(
            sealed_file::open(&key(), id, 200_000, &changed),
            Err(Damaged::Chunk(chunk)),
            "a byte at {offset}"
        );
    }
}

#[test]
fn a_sealed_file_whose_id_differs_is_damaged() {
    let sealed = sealed_file::seal(&key(), &file(10)).unwrap();
    let other = FileId([7; 32]);
    assert_eq!(
        sealed_file::open(&key(), other, 10, &sealed.bytes),
        Err(Damaged::Id)
    );
    // A changed byte changes the id the relay checked: it is caught there
    // first.
    let mut changed = sealed.bytes.clone();
    changed[HEADER] ^= 1;
    assert_eq!(
        sealed_file::open(&key(), sealed.id, 10, &changed),
        Err(Damaged::Id)
    );
}

#[test]
fn another_key_opens_no_chunk() {
    let sealed = sealed_file::seal(&key(), &file(10)).unwrap();
    let other = FileKey::from_bytes([0x43; 32]);
    assert_eq!(
        sealed_file::open(&other, sealed.id, 10, &sealed.bytes),
        Err(Damaged::Chunk(0))
    );
}

#[test]
fn swapped_chunks_are_damaged() {
    let size = 3 * CHUNK;
    let sealed = sealed_file::seal(&key(), &file(size)).unwrap();
    let mut swapped = sealed.bytes[..HEADER].to_vec();
    swapped.extend_from_slice(&sealed.bytes[HEADER + SEALED_CHUNK..HEADER + 2 * SEALED_CHUNK]);
    swapped.extend_from_slice(&sealed.bytes[HEADER..HEADER + SEALED_CHUNK]);
    swapped.extend_from_slice(&sealed.bytes[HEADER + 2 * SEALED_CHUNK..]);
    assert_eq!(
        sealed_file::open(&key(), id_of(&swapped), size as u64, &swapped),
        Err(Damaged::Chunk(0))
    );
}

#[test]
fn a_file_cut_off_after_a_chunk_is_damaged() {
    // The first chunk of a file of two chunks, presented as a whole file of
    // one chunk: it was sealed as not the last, so it does not open as the
    // last.
    let sealed = sealed_file::seal(&key(), &file(CHUNK + 1)).unwrap();
    let cut = &sealed.bytes[..HEADER + SEALED_CHUNK];
    assert_eq!(
        sealed_file::open(&key(), id_of(cut), CHUNK as u64, cut),
        Err(Damaged::Chunk(0))
    );
}

#[test]
fn a_sealed_file_of_another_length_than_its_size_gives_is_damaged() {
    // 100 bytes pad to 104, as do 97 to 103; 96 and 105 do not.
    let sealed = sealed_file::seal(&key(), &file(100)).unwrap();
    for size in [96, 105, sealed_file::LARGEST + 1] {
        assert_eq!(
            sealed_file::open(&key(), sealed.id, size, &sealed.bytes),
            Err(Damaged::Size),
            "size {size}"
        );
    }
    let short = &sealed.bytes[..sealed.bytes.len() - 1];
    assert_eq!(
        sealed_file::open(&key(), id_of(short), 100, short),
        Err(Damaged::Size)
    );
}

#[test]
fn a_header_of_another_format_or_suite_is_damaged() {
    let sealed = sealed_file::seal(&key(), &file(100)).unwrap();
    for offset in [0, 16, 24] {
        let mut changed = sealed.bytes.clone();
        changed[offset] ^= 1;
        assert_eq!(
            sealed_file::open(&key(), id_of(&changed), 100, &changed),
            Err(Damaged::Header),
            "a byte at {offset}"
        );
    }
}

#[test]
fn a_chunk_opens_on_its_own_at_its_index() {
    // A member checks a download chunk by chunk as it arrives, and resumes
    // after the last chunk that verified.
    let bytes = file(3 * CHUNK + 10);
    let sealed = sealed_file::seal(&key(), &bytes).unwrap();
    let layout = Layout::of(bytes.len() as u64).unwrap();
    let cipher = sealed_file::ChunkCipher::new(&key());
    let mut opened = Vec::new();
    for i in 0..layout.chunks() {
        let start = layout.chunk_start(i) as usize;
        let end = start + layout.chunk_len(i) + 40;
        let chunk = cipher
            .open(i, layout.is_last(i), &sealed.bytes[start..end])
            .unwrap();
        opened.extend_from_slice(&chunk);
    }
    opened.truncate(bytes.len());
    assert_eq!(opened, bytes);
    let start = layout.chunk_start(1) as usize;
    let chunk = &sealed.bytes[start..start + SEALED_CHUNK];
    assert_eq!(cipher.open(2, false, chunk), Err(Damaged::Chunk(2)));
    assert_eq!(cipher.open(1, true, chunk), Err(Damaged::Chunk(1)));
}

#[test]
fn a_file_key_prints_no_bytes() {
    let key = FileKey::from_bytes([0xab; 32]);
    let printed = format!("{key:?}");
    assert_eq!(printed, "FileKey(<redacted>)");
    let generated = format!("{:?}", FileKey::generate());
    assert_eq!(generated, "FileKey(<redacted>)");
}

#[test]
fn a_file_id_prints_as_hex() {
    let id = FileId([0xab; 32]);
    assert_eq!(id.to_string(), "ab".repeat(32));
}
