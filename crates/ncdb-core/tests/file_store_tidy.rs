//! How the member's file store tidies up (RFC 0022, "On a member"; pm,
//! 2026-12-29, NOC-853): it removes a leftover `.adding`, removes a file
//! under its own name that has no row, since a row is written before the
//! name and such a file was being let go, and forgets a row whose file is
//! not there whole. A store can be built without tidying, as a browser
//! does, and tidy later from a listing taken at any time; it never touches
//! a file this store is adding or downloading meanwhile.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{FileStore, Local, MemoryStorage, Storage, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file::{self, FileId, Sealed};
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x52; 16]);
const CHUNK: usize = sealed_file::CHUNK;

fn sealed(size: usize) -> (Sealed, FileReference) {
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
    (sealed, reference)
}

/// Storage with what a killed app leaves: a leftover `.adding`, a file
/// under its own name without a row (killed during a release), and a row
/// without its file (killed between the row and the rename).
fn left_behind(view: &mut View) -> (MemoryStorage, FileId, FileId, String) {
    let mut storage = MemoryStorage::default();
    let adding = layout::adding(SPACE, [0x11; 16]);
    storage.append(&adding, &[1, 2, 3]).unwrap();
    let (unrowed, unrowed_ref) = sealed(10);
    storage
        .append(&layout::file(SPACE, unrowed_ref.id), &unrowed.bytes)
        .unwrap();
    let (gone, gone_ref) = sealed(20);
    view.note_stored_file(SPACE, gone_ref.id, gone.bytes.len() as u64)
        .unwrap();
    (storage, unrowed_ref.id, gone_ref.id, adding)
}

#[test]
fn a_store_built_without_tidying_touches_nothing() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (storage, unrowed, gone, adding) = left_behind(&mut view);
    let store = FileStore::untidied(storage);
    assert!(store.storage().get(&adding).is_some());
    assert!(store.storage().get(&layout::file(SPACE, unrowed)).is_some());
    assert!(view.stored_file(SPACE, gone).unwrap().is_some());
}

#[test]
fn tidying_removes_a_leftover_add_and_a_file_without_a_row_and_forgets_a_row_without_a_file() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (storage, unrowed, gone, adding) = left_behind(&mut view);
    let mut store = FileStore::untidied(storage);
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(store.storage().get(&adding).is_none());
    assert!(store.storage().get(&layout::file(SPACE, unrowed)).is_none());
    assert_eq!(view.stored_file(SPACE, gone).unwrap(), None);
}

#[test]
fn opening_a_store_removes_a_file_without_a_row_on_every_target() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let (storage, unrowed, _, _) = left_behind(&mut view);
    let store = FileStore::new(storage, &mut view).unwrap();
    assert!(store.storage().get(&layout::file(SPACE, unrowed)).is_none());
}

#[test]
fn tidying_keeps_an_add_that_runs_meanwhile_and_the_add_finishes() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(MemoryStorage::default());
    let bytes: Vec<u8> = (0..3 * CHUNK).map(|i| (i % 7) as u8).collect();
    let mut add = store.add(SPACE, bytes.len() as u64).unwrap();
    add.push(&mut store, &bytes[..CHUNK + 5]).unwrap();
    // The listing the tidying works from holds the running add's file.
    let listed = store.storage().list().unwrap();
    assert!(listed.iter().any(|name| layout::is_adding(name)));
    store.tidy(&mut view, &listed).unwrap();
    assert!(
        store
            .storage()
            .list()
            .unwrap()
            .iter()
            .any(|name| layout::is_adding(name))
    );
    add.push(&mut store, &bytes[CHUNK + 5..]).unwrap();
    let (id, _) = add.finish(&mut store, &mut view).unwrap();
    assert_eq!(store.local(SPACE, id).unwrap(), Local::Here);
    assert!(view.stored_file(SPACE, id).unwrap().is_some());
}

#[test]
fn tidying_keeps_a_download_that_runs_meanwhile_and_the_download_finishes() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(MemoryStorage::default());
    let (sealed, reference) = sealed(2 * CHUNK);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes[..CHUNK]).unwrap();
    let listed = store.storage().list().unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert!(
        store
            .storage()
            .get(&layout::part(SPACE, reference.id))
            .is_some()
    );
    download.push(&mut store, &sealed.bytes[CHUNK..]).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
}

#[test]
fn tidying_from_an_older_listing_keeps_what_was_written_since() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    let mut store = FileStore::untidied(MemoryStorage::default());
    // The listing is taken before a download finishes a file.
    let listed = store.storage().list().unwrap();
    let (sealed, reference) = sealed(10);
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    store.tidy(&mut view, &listed).unwrap();
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
    assert!(view.stored_file(SPACE, reference.id).unwrap().is_some());
}
