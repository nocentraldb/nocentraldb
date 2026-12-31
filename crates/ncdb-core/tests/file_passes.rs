//! Sealing a stored file twice, so that it goes up without a sealed copy on
//! the device (RFC 0022, "Large files in a browser"; NOC-1084): the second
//! pass hands out the parts the first pass hashed, byte for byte, and no
//! byte of a part that changed between the readings.

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_passes::{FirstPass, Part, Plan, Reseal, SecondPass};
use ncdb_core::file_sealer::Length;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, TooLarge};
use sha2::{Digest, Sha256};

const CHUNK: usize = sealed_file::CHUNK;
const PART: usize = sealed_file::PART;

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

fn plan(file: &[u8], piece: usize) -> Plan {
    let mut first = FirstPass::new(&key(), file.len() as u64).expect("below 1 GiB");
    for piece in file.chunks(piece.max(1)) {
        first.push(piece).expect("within the size");
    }
    first.finish().expect("every byte arrived")
}

/// Every part a second pass over `file` hands out, until it ends.
fn second(plan: &Plan, file: &[u8], piece: usize) -> (Vec<Part>, Option<Reseal>) {
    let mut pass = SecondPass::new(&key(), plan);
    let mut parts = Vec::new();
    for piece in file.chunks(piece.max(1)) {
        match pass.push(piece) {
            Ok(more) => parts.extend(more),
            Err(end) => return (parts, Some(end)),
        }
    }
    match pass.finish() {
        Ok(more) => parts.extend(more),
        Err(end) => return (parts, Some(end)),
    }
    (parts, None)
}

fn joined(parts: &[Part]) -> Vec<u8> {
    parts.iter().flat_map(|part| part.bytes.clone()).collect()
}

#[test]
fn the_second_pass_gives_what_sealing_in_memory_gives_with_the_same_nonces() {
    for size in [0, 1, CHUNK - 1, CHUNK, 3 * CHUNK + 17, PART] {
        let file = file(size);
        let whole = sealed_file::seal_with_nonces(&key(), &file, nonce).expect("below 1 GiB");
        let mut first = FirstPass::with_nonces(&key(), size as u64, nonce).expect("below 1 GiB");
        first.push(&file).expect("within the size");
        let plan = first.finish().expect("every byte arrived");
        assert_eq!(plan.id(), whole.id, "size {size}");
        assert_eq!(plan.size(), size as u64);
        let hashes: Vec<[u8; 32]> = whole
            .bytes
            .chunks(PART)
            .map(|part| Sha256::digest(part).into())
            .collect();
        assert_eq!(plan.parts(), hashes.as_slice(), "size {size}");

        let (parts, end) = second(&plan, &file, CHUNK + 3);
        assert_eq!(end, None, "size {size}");
        let indexes: Vec<u64> = parts.iter().map(|part| part.index).collect();
        assert_eq!(indexes, (0..hashes.len() as u64).collect::<Vec<_>>());
        assert_eq!(joined(&parts), whole.bytes, "size {size}");
    }
}

#[test]
fn the_parts_of_a_second_pass_open_to_the_file_under_the_plans_id() {
    let file = file(2 * PART + 1);
    let plan = plan(&file, 1_000_003);
    assert_eq!(plan.parts().len(), 3);
    let (parts, end) = second(&plan, &file, 65_000);
    assert_eq!(end, None);
    assert!(parts[..2].iter().all(|part| part.bytes.len() == PART));
    let opened =
        sealed_file::open(&key(), plan.id(), file.len() as u64, &joined(&parts)).expect("opens");
    assert_eq!(*opened, file);
}

#[test]
fn a_second_pass_over_the_same_plan_gives_the_same_parts_again() {
    let file = file(PART + 5);
    let plan = plan(&file, CHUNK);
    let (once, _) = second(&plan, &file, CHUNK);
    let (again, _) = second(&plan, &file, 7_777);
    assert_eq!(once, again);
}

#[test]
fn a_part_that_changed_between_the_readings_is_never_handed_out() {
    let size = 2 * PART + 1;
    let file = file(size);
    let plan = plan(&file, CHUNK);
    let (whole, _) = second(&plan, &file, CHUNK);
    // A byte in each part: the first, one in the middle, and the last byte
    // of the file, in the short last part.
    for (changed, part) in [(0, 0), (PART + 100_000, 1), (size - 1, 2)] {
        let mut other = file.clone();
        other[changed] ^= 1;
        let (parts, end) = second(&plan, &other, CHUNK);
        assert_eq!(end, Some(Reseal::Changed { part }), "byte {changed}");
        let indexes: Vec<u64> = parts.iter().map(|part| part.index).collect();
        assert_eq!(indexes, (0..part).collect::<Vec<_>>(), "byte {changed}");
        assert_eq!(parts[..], whole[..part as usize], "byte {changed}");
    }
}

#[test]
fn a_second_pass_that_ended_on_a_changed_part_hands_out_nothing_more() {
    let file = file(PART + 5);
    let plan = plan(&file, CHUNK);
    let mut other = file.clone();
    other[3] ^= 1;
    let mut pass = SecondPass::new(&key(), &plan);
    let mut handed = Vec::new();
    let mut ended = None;
    for piece in other.chunks(CHUNK) {
        match pass.push(piece) {
            Ok(parts) => handed.extend(parts),
            Err(end) => {
                ended = Some(end);
                break;
            }
        }
    }
    assert_eq!(ended, Some(Reseal::Changed { part: 0 }));
    assert!(handed.is_empty());
    // The file as the first pass read it, from where the pass stopped: the
    // pass stays ended.
    assert_eq!(pass.push(&file[..1]), Err(Reseal::Changed { part: 0 }));
    assert_eq!(pass.finish(), Err(Reseal::Changed { part: 0 }));
}

#[test]
fn a_file_changed_to_another_key_is_caught_as_a_change() {
    let file = file(10);
    let plan = plan(&file, 10);
    let mut pass = SecondPass::new(&FileKey::from_bytes([0x43; 32]), &plan);
    // Its one part is the short last one: it is checked at the end, and
    // nothing is handed out before.
    assert_eq!(pass.push(&file), Ok(Vec::new()));
    assert_eq!(pass.finish(), Err(Reseal::Changed { part: 0 }));
}

#[test]
fn bytes_beyond_the_plans_size_or_short_of_it_end_the_second_pass() {
    let file = file(10);
    let plan = plan(&file, 10);
    let mut pass = SecondPass::new(&key(), &plan);
    assert_eq!(pass.push(&[0; 11]), Err(Reseal::Length));
    let mut pass = SecondPass::new(&key(), &plan);
    assert_eq!(pass.push(&file[..9]), Ok(Vec::new()));
    assert_eq!(pass.finish(), Err(Reseal::Length));
}

#[test]
fn the_first_pass_refuses_a_wrong_length_and_a_size_above_one_gib() {
    let mut first = FirstPass::new(&key(), 10).expect("below 1 GiB");
    assert_eq!(first.push(&file(11)).err(), Some(Length));
    let mut first = FirstPass::new(&key(), 10).expect("below 1 GiB");
    first.push(&file(9)).expect("within the size");
    assert_eq!(first.finish().err(), Some(Length));
    assert_eq!(
        FirstPass::new(&key(), sealed_file::LARGEST + 1).err(),
        Some(TooLarge)
    );
}

#[test]
fn two_first_passes_over_one_file_take_other_nonces() {
    let file = file(10);
    assert_ne!(plan(&file, 10).id(), plan(&file, 10).id());
}
