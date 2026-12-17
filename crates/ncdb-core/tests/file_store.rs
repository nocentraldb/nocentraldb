//! The member's store of stored files (RFC 0022, "On a member" and "At the
//! relay"; pm, 2026-12-17, NOC-953): a download lands under the file's own
//! name only once every chunk and the file id verified, resumes from what
//! its `.part` holds, and leaves nothing when it is damaged; a file is
//! opened chunk by chunk, checked as it is read; an upload reads its parts
//! from the store; and `stored_files` records what the store holds.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{FileStore, Local, MemoryStorage, StoreError, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, Damaged, Sealed};
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x51; 16]);
const CHUNK: usize = sealed_file::CHUNK;
const NOON: u64 = 1_794_312_000_000;

fn file(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

/// A file of `size` bytes sealed under a fresh key, and its reference.
fn sealed(size: usize) -> (Vec<u8>, Sealed, FileReference) {
    let file = file(size);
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

fn view(db: &MemDb) -> View {
    View::open(&db.0, &lock()).unwrap()
}

/// Opens the stored file whole into a vector.
fn read(
    store: &FileStore<MemoryStorage>,
    view: &mut View,
    reference: &FileReference,
) -> Result<Vec<u8>, StoreError> {
    let mut bytes = Vec::new();
    store.open(view, SPACE, reference, NOON, |piece| {
        bytes.extend_from_slice(piece)
    })?;
    Ok(bytes)
}

#[test]
fn a_download_lands_under_its_name_only_once_it_verified_and_is_recorded() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default());
    let (file, sealed, reference) = sealed(2 * CHUNK + 9);
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Absent);

    let mut download = store.download(SPACE, &reference).unwrap();
    assert_eq!(download.resume_from(), 0);
    let half = sealed.bytes.len() / 2;
    download.push(&mut store, &sealed.bytes[..half]).unwrap();
    assert!(
        matches!(store.local(SPACE, reference.id).unwrap(), Local::Partial(n) if n > 0 && n <= half as u64)
    );
    assert!(
        store
            .storage()
            .get(&layout::file(SPACE, reference.id))
            .is_none()
    );
    download.push(&mut store, &sealed.bytes[half..]).unwrap();
    download.finish(&mut store, &mut view).unwrap();

    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
    assert!(
        store
            .storage()
            .get(&layout::part(SPACE, reference.id))
            .is_none()
    );
    assert_eq!(
        store.storage().get(&layout::file(SPACE, reference.id)),
        Some(&sealed.bytes)
    );
    let record = view.stored_file(SPACE, reference.id).unwrap().unwrap();
    assert_eq!(record.sealed_size, sealed.bytes.len() as u64);
    assert!(
        record.committed,
        "a file loaded from the relay is committed there"
    );
    assert_eq!(read(&store, &mut view, &reference).unwrap(), file);
}

#[test]
fn a_broken_download_resumes_from_what_its_part_holds() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default());
    let (file, sealed, reference) = sealed(3 * CHUNK);
    let cut = sealed_file::HEADER_LEN + CHUNK + 40 + 500;
    let mut first = store.download(SPACE, &reference).unwrap();
    first.push(&mut store, &sealed.bytes[..cut]).unwrap();
    drop(first);

    // The app restarts: a new download picks up what the store kept.
    let mut store = FileStore::new(store.into_storage());
    let mut resumed = store.download(SPACE, &reference).unwrap();
    let from = resumed.resume_from() as usize;
    assert_eq!(from, sealed_file::HEADER_LEN + CHUNK + 40);
    resumed.push(&mut store, &sealed.bytes[from..]).unwrap();
    resumed.finish(&mut store, &mut view).unwrap();
    assert_eq!(read(&store, &mut view, &reference).unwrap(), file);
}

#[test]
fn a_damaged_download_leaves_nothing_behind() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default());
    let (_, sealed, reference) = sealed(2 * CHUNK);
    let mut bytes = sealed.bytes.clone();
    bytes[sealed_file::HEADER_LEN + CHUNK + 40 + 7] ^= 1;
    let mut download = store.download(SPACE, &reference).unwrap();
    let error = download.push(&mut store, &bytes).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Chunk(1)))),
        "{error:?}"
    );
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Absent);
    assert!(store.storage().is_empty());
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn chunks_that_verify_under_another_id_leave_nothing_behind() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default());
    let (_, sealed, mut reference) = sealed(CHUNK + 1);
    reference.id = sealed_file::FileId([7; 32]);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    let error = download.finish(&mut store, &mut view).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Id))),
        "{error:?}"
    );
    assert!(store.storage().is_empty());
    assert_eq!(view.stored_file(SPACE, reference.id).unwrap(), None);
}

#[test]
fn opening_a_file_notes_the_last_opening_and_a_changed_byte_is_damage() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default());
    let (_, sealed, reference) = sealed(CHUNK + 1);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    read(&store, &mut view, &reference).unwrap();
    assert_eq!(
        view.stored_file(SPACE, reference.id)
            .unwrap()
            .unwrap()
            .last_opened,
        Some(NOON)
    );

    let name = layout::file(SPACE, reference.id);
    store.storage_mut().get_mut(&name).unwrap()[100] ^= 1;
    let error = read(&store, &mut view, &reference).err();
    assert!(
        matches!(error, Some(StoreError::Damaged(Damaged::Chunk(0)))),
        "{error:?}"
    );
}

#[test]
fn opening_a_file_the_store_does_not_hold_is_not_local() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let store = FileStore::new(MemoryStorage::default());
    let (_, _, reference) = sealed(10);
    assert!(matches!(
        read(&store, &mut view, &reference),
        Err(StoreError::NotLocal)
    ));
}

#[test]
fn an_upload_reads_its_parts_from_the_store_and_they_hash_to_the_id() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = view(&db);
    let mut store = FileStore::new(MemoryStorage::default());
    // Above one part of 8 MiB.
    let (_, sealed, reference) = sealed(sealed_file::PART + 1000);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();

    let parts = store.part_hashes(SPACE, reference.id).unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(sealed_file::file_id(&parts), reference.id);
    let first = store.read_part(SPACE, reference.id, 0).unwrap();
    let second = store.read_part(SPACE, reference.id, 1).unwrap();
    assert_eq!(first.len(), sealed_file::PART);
    assert_eq!([first, second].concat(), sealed.bytes);
}
