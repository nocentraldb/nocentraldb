//! The member's store of stored files in a directory beside the database
//! (RFC 0022, "On a member"; pm, 2026-12-17, NOC-953), natively: a
//! download lands at `<database file>-files/<space id>/<file id>` and
//! outlives the store that wrote it. A browser keeps its files in its
//! private file system instead (step 5), so these tests run natively only.
#![cfg(not(target_arch = "wasm32"))]

#[path = "support/view.rs"]
mod view_support;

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

    let mut store = FileStore::new(DirectoryStorage::new(directory.clone()));
    let mut download = store.download(SPACE, &reference).unwrap();
    download.push(&mut store, &sealed.bytes[..1000]).unwrap();
    assert!(directory.join(layout::part(SPACE, reference.id)).exists());
    download.push(&mut store, &sealed.bytes[1000..]).unwrap();
    download.finish(&mut store, &mut view).unwrap();
    let path = directory.join(layout::file(SPACE, reference.id));
    assert_eq!(std::fs::read(&path).unwrap(), sealed.bytes);
    assert!(!directory.join(layout::part(SPACE, reference.id)).exists());

    let store = FileStore::new(DirectoryStorage::new(directory.clone()));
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
