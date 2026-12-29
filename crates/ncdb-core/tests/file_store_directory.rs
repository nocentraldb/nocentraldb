//! The member's store of stored files in a directory beside the database
//! (RFC 0022, "On a member"; pm, 2026-12-17, NOC-953), natively: a
//! download lands at `<database file>-files/<space id>/<file id>` and
//! outlives the store that wrote it. A browser keeps its files in its
//! private file system instead (step 5), so these tests run natively only.
#![cfg(not(target_arch = "wasm32"))]

#[path = "support/view.rs"]
mod view_support;

// Every core test file routes #[test] to wasm-bindgen-test on wasm32
// (NOC-10); this one compiles to nothing there.
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::file_reference::FileReference;
use ncdb_core::file_store::{DirectoryStorage, FileStore, Local, layout};
use ncdb_core::ids::SpaceId;
use ncdb_core::keys::FileKey;
use ncdb_core::sealed_file;
use ncdb_core::view::View;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x51; 16]);

#[test]
fn a_download_lands_beside_the_database_and_outlives_its_store() {
    let db = TempDb::new("file-store");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let directory = layout::directory(&db.0);
    let _ = std::fs::remove_dir_all(&directory);
    let file: Vec<u8> = (0..100_000).map(|i| (i % 251) as u8).collect();
    let key = FileKey::generate();
    let sealed = sealed_file::seal(&key, &file).unwrap();
    let reference = FileReference {
        id: sealed.id,
        key,
        size: file.len() as u64,
        media_type: "application/octet-stream".into(),
        name: None,
    };

    let mut store = FileStore::new(DirectoryStorage::new(directory.clone()), &mut view).unwrap();
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes[..1000]).unwrap();
    assert!(directory.join(layout::part(SPACE, reference.id)).exists());
    download.push(&mut store, &sealed.bytes[1000..]).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    let path = directory.join(layout::file(SPACE, reference.id));
    assert_eq!(std::fs::read(&path).unwrap(), sealed.bytes);
    assert!(!directory.join(layout::part(SPACE, reference.id)).exists());

    let store = FileStore::new(DirectoryStorage::new(directory.clone()), &mut view).unwrap();
    assert_eq!(store.local(SPACE, reference.id).unwrap(), Local::Here);
    let mut opened = Vec::new();
    store
        .open(&mut view, SPACE, &reference, 1, |piece| {
            opened.extend_from_slice(piece)
        })
        .unwrap();
    assert_eq!(opened, file);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_leftover_add_in_the_directory_is_removed_on_the_next_open() {
    let db = TempDb::new("file-store-sweep");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let directory = layout::directory(&db.0);
    let _ = std::fs::remove_dir_all(&directory);
    let mut store = FileStore::new(DirectoryStorage::new(directory.clone()), &mut view).unwrap();
    let mut adding = store.add(SPACE, 200_000).unwrap();
    adding.push(&mut store, &[7; 100_000]).unwrap();
    drop(adding);
    let space_dir = directory
        .join(layout::file(SPACE, ncdb_core::sealed_file::FileId([0; 32])))
        .parent()
        .unwrap()
        .to_path_buf();
    assert_eq!(std::fs::read_dir(&space_dir).unwrap().count(), 1);

    let _store = FileStore::new(DirectoryStorage::new(directory.clone()), &mut view).unwrap();
    assert_eq!(std::fs::read_dir(&space_dir).unwrap().count(), 0);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_copy_into_another_space_lies_beside_the_first_on_disk() {
    let db = TempDb::new("file-store-copy");
    let mut view = View::open(&db.0, &lock()).unwrap();
    let directory = layout::directory(&db.0);
    let _ = std::fs::remove_dir_all(&directory);
    let file: Vec<u8> = (0..100_000).map(|i| (i % 251) as u8).collect();
    let mut store = FileStore::new(DirectoryStorage::new(directory.clone()), &mut view).unwrap();
    let mut adding = store.add(SPACE, file.len() as u64).unwrap();
    adding.push(&mut store, &file).unwrap();
    let (id, _) = adding.finish(&mut store, &mut view).unwrap();
    let to = SpaceId([0x52; 16]);

    store.copy(&mut view, SPACE, to, id).unwrap();
    assert_eq!(
        std::fs::read(directory.join(layout::file(to, id))).unwrap(),
        std::fs::read(directory.join(layout::file(SPACE, id))).unwrap()
    );
    assert!(view.stored_file(to, id).unwrap().unwrap().committed);
    std::fs::remove_dir_all(&directory).unwrap();
}
