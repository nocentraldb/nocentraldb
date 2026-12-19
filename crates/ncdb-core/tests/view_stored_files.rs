//! The stored files this device holds, in the table `stored_files` of the
//! member's SQLite file (RFC 0022, "On a member"; pm, 2026-12-17,
//! NOC-953): for each its sealed size, whether the relay committed it, and
//! when this device last opened it. `space.files.info` reads the last
//! opening, `db.files.localSize` the sizes, and the SDK uploads the files
//! the relay has not committed. Like `shreds_held`, the table is not
//! computed from the log, so nothing rebuilds it.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;
use ncdb_core::view::{StoredFileRecord, View};
use rusqlite::Connection;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x51; 16]);
const OTHER: SpaceId = SpaceId([0x52; 16]);
const F: FileId = FileId([0xf1; 32]);
const G: FileId = FileId([0xf2; 32]);

/// 2026-11-10T12:00:00Z, in milliseconds since the Unix epoch.
const NOON: u64 = 1_794_312_000_000;

#[test]
fn a_file_this_device_never_held_has_no_record() {
    let db = MemDb::new();
    let _keep = db.connect();
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.stored_file(SPACE, F).unwrap(), None);
}

#[test]
fn a_file_noted_is_uncommitted_and_never_opened_and_noting_it_again_keeps_it() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.note_stored_file(SPACE, F, 1065).unwrap();
    assert_eq!(
        view.stored_file(SPACE, F).unwrap(),
        Some(StoredFileRecord {
            sealed_size: 1065,
            committed: false,
            last_opened: None
        })
    );
    view.note_stored_file_committed(SPACE, F).unwrap();
    view.note_stored_file(SPACE, F, 1065).unwrap();
    assert!(view.stored_file(SPACE, F).unwrap().unwrap().committed);
    // The same file in another space is another record.
    assert_eq!(view.stored_file(OTHER, F).unwrap(), None);
}

#[test]
fn opening_a_file_records_the_last_time() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.note_stored_file(SPACE, F, 1065).unwrap();
    view.note_stored_file_opened(SPACE, F, NOON).unwrap();
    view.note_stored_file_opened(SPACE, F, NOON + 1000).unwrap();
    assert_eq!(
        view.stored_file(SPACE, F).unwrap().unwrap().last_opened,
        Some(NOON + 1000)
    );
}

#[test]
fn the_files_the_relay_has_not_committed_and_the_local_size_are_listed() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.note_stored_file(SPACE, F, 1000).unwrap();
    view.note_stored_file(SPACE, G, 2000).unwrap();
    view.note_stored_file(OTHER, F, 1000).unwrap();
    view.note_stored_file_committed(SPACE, G).unwrap();
    assert_eq!(
        view.uncommitted_stored_files().unwrap(),
        vec![(SPACE, F), (OTHER, F)]
    );
    assert_eq!(view.stored_files_size().unwrap(), 4000);
}

#[test]
fn the_records_outlive_a_close_and_a_database_from_before_gains_the_table() {
    let db = TempDb::new("stored-files");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.note_stored_file(SPACE, F, 1000).unwrap();
    }
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(
        view.stored_file(SPACE, F).unwrap().unwrap().sealed_size,
        1000
    );
    drop(view);

    Connection::open(&db.0)
        .unwrap()
        .execute_batch("DROP TABLE stored_files")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert_eq!(view.stored_file(SPACE, F).unwrap(), None);
    assert_eq!(view.stored_files_size().unwrap(), 0);
}
