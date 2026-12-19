//! How the member's file store recovers (RFC 0022, "On a member" and "At
//! the relay"; pm, 2026-12-18, NOC-953): a `.part` that fails its re-check
//! or ends inside a chunk is cut back to the last chunk that verified and
//! the download resumes from there; a chunk that fails from the relay keeps
//! the chunks before it; a download damaged in its size, header or id
//! leaves nothing; a download refuses every push and its finish after an
//! error; a file's `stored_files` row is written before the file takes its
//! name, and opening the store drops a row whose file is not there whole.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{FileStore, Local, MemoryStorage, Storage, StoreError, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Damaged, Sealed};
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x51; 16]);
const CHUNK: usize = sealed_file::CHUNK;
const SEALED_CHUNK: usize = CHUNK + sealed_file::CHUNK_OVERHEAD;
const HEADER: usize = sealed_file::HEADER_LEN;

fn sealed(size: usize) -> (Vec<u8>, Sealed, FileReference) {
    let file: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    let key = FileKey::generate();
    let sealed = sealed_file::seal(&key, &file).expect("below 1 GiB");
    let reference = FileReference {
        id: sealed.id,
        key,
        size: size as u64,
        media_type: "image/jpeg".into(),
        name: None,
    };
    (file, sealed, reference)
}

fn part_len(store: &FileStore<MemoryStorage>, reference: &FileReference) -> usize {
    store
        .storage()
        .get(&layout::part(SPACE, reference.id))
        .map_or(0, Vec::len)
}

/// Downloads the first `bytes` of `sealed` into `store`, then drops the
/// download, as a restart does.
fn break_off(
    store: &mut FileStore<MemoryStorage>,
    sealed: &Sealed,
    reference: &FileReference,
    bytes: usize,
) {
    let mut download = store.download(SPACE, reference).unwrap();
    download.push(store, &sealed.bytes[..bytes]).unwrap();
}

#[test]
fn a_part_that_ends_inside_a_chunk_is_cut_back_to_the_last_chunk_that_verified() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (file, sealed, reference) = sealed(4 * CHUNK);
    let verified = HEADER + 2 * SEALED_CHUNK;
    break_off(&mut store, &sealed, &reference, verified);
    // A crash in the middle of an append leaves half a chunk behind.
    let name = layout::part(SPACE, reference.id);
    store
        .storage_mut()
        .append(&name, &sealed.bytes[verified..verified + 500])
        .unwrap();

    let mut download = store.download(SPACE, &reference).unwrap();
    assert_eq!(download.resume_from(), verified as u64);
    assert_eq!(part_len(&store, &reference), verified);
    download
        .push(&mut store, &sealed.bytes[verified..])
        .unwrap();
    download.finish(&mut store, &mut view).unwrap();
    let mut opened = Vec::new();
    store
        .open(&mut view, SPACE, &reference, 1, |b| {
            opened.extend_from_slice(b)
        })
        .unwrap();
    assert_eq!(opened, file);
}

#[test]
fn a_part_whose_chunk_changed_is_cut_back_to_the_chunks_before_it() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(4 * CHUNK);
    break_off(&mut store, &sealed, &reference, HEADER + 3 * SEALED_CHUNK);
    let name = layout::part(SPACE, reference.id);
    store.storage_mut().get_mut(&name).unwrap()[HEADER + SEALED_CHUNK + 9] ^= 1;

    let download = store.download(SPACE, &reference).unwrap();
    assert_eq!(download.resume_from(), (HEADER + SEALED_CHUNK) as u64);
    assert_eq!(part_len(&store, &reference), HEADER + SEALED_CHUNK);
    assert_eq!(
        store.local(SPACE, reference.id).unwrap(),
        Local::Partial((HEADER + SEALED_CHUNK) as u64)
    );
}

#[test]
fn a_chunk_that_fails_from_the_relay_keeps_the_chunks_before_it_for_resuming() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (file, sealed, reference) = sealed(3 * CHUNK);
    let mut bytes = sealed.bytes.clone();
    bytes[HEADER + SEALED_CHUNK + 7] ^= 1;
    let mut download = store.download(SPACE, &reference).unwrap();
    let error = download.push(&mut store, &bytes).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Chunk(1)))),
        "{error:?}"
    );
    assert_eq!(part_len(&store, &reference), HEADER + SEALED_CHUNK);

    let mut again = store.download(SPACE, &reference).unwrap();
    let from = again.resume_from() as usize;
    assert_eq!(from, HEADER + SEALED_CHUNK);
    again.push(&mut store, &sealed.bytes[from..]).unwrap();
    again.finish(&mut store, &mut view).unwrap();
    let mut opened = Vec::new();
    store
        .open(&mut view, SPACE, &reference, 1, |b| {
            opened.extend_from_slice(b)
        })
        .unwrap();
    assert_eq!(opened, file);
}

#[test]
fn a_download_whose_header_is_foreign_leaves_nothing() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(10);
    let mut bytes = sealed.bytes.clone();
    bytes[16] = 9;
    let mut download = store.download(SPACE, &reference).unwrap();
    let error = download.push(&mut store, &bytes).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Header))),
        "{error:?}"
    );
    assert!(store.storage().is_empty());
}

#[test]
fn after_an_error_a_download_refuses_every_push_and_its_finish() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    let past = [sealed.bytes.as_slice(), &[0]].concat();
    assert!(matches!(
        download.push(&mut store, &past),
        Err(StoreError::Damaged(Damaged::Size))
    ));
    assert!(download.push(&mut store, &sealed.bytes).is_err());
    assert!(download.finish(&mut store, &mut view).is_err());
    assert!(
        store
            .storage()
            .get(&layout::file(SPACE, reference.id))
            .is_none()
    );
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn opening_a_damaged_file_keeps_it_and_notes_no_opening() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    let name = layout::file(SPACE, reference.id);
    store.storage_mut().get_mut(&name).unwrap()[HEADER + 3] ^= 1;
    let changed = store.storage().get(&name).unwrap().clone();

    assert!(store.open(&mut view, SPACE, &reference, 7, |_| {}).is_err());
    assert_eq!(store.storage().get(&name), Some(&changed));
    assert_eq!(
        view.stored_file(SPACE, reference.id)
            .unwrap()
            .unwrap()
            .last_opened,
        None
    );
}

#[test]
fn opening_drops_a_row_whose_file_is_not_there() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (_, sealed, reference) = sealed(CHUNK + 1);
    // An app that stopped after writing a file's row, before its rename.
    view.note_stored_file(SPACE, reference.id, sealed.bytes.len() as u64)
        .unwrap();
    let _store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
    assert_eq!(view.stored_files_size().unwrap(), 0);
}

#[test]
fn opening_keeps_the_row_of_a_whole_file_and_drops_one_of_a_shorter_file() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::new(MemoryStorage::default(), &mut view).unwrap();
    let (_, whole, whole_ref) = sealed(10);
    let (_, short, short_ref) = sealed(CHUNK + 1);
    for (sealed, reference) in [(&whole, &whole_ref), (&short, &short_ref)] {
        let mut download = store.download(SPACE, reference).unwrap();
        download.push(&mut store, &sealed.bytes).unwrap();
        download.finish(&mut store, &mut view).unwrap();
    }
    let name = layout::file(SPACE, short_ref.id);
    store.storage_mut().get_mut(&name).unwrap().truncate(100);

    let _store = FileStore::new(store.into_storage(), &mut view).unwrap();
    assert!(view.stored_file(SPACE, whole_ref.id).unwrap().is_some());
    assert_eq!(view.stored_file(SPACE, short_ref.id).unwrap(), None);
}
