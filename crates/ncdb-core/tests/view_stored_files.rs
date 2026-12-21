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
            last_opened: None,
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

#[test]
fn a_file_noted_as_added_is_unset_until_a_write_sets_it() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.note_stored_file_added(SPACE, F, 1065).unwrap();
    // A file the relay sent was never added on this device.
    view.note_stored_file_as(SPACE, G, 2000, true).unwrap();
    assert_eq!(
        view.stored_file(SPACE, F).unwrap(),
        Some(StoredFileRecord {
            sealed_size: 1065,
            committed: false,
            last_opened: None,
        })
    );
    assert!(view.stored_file_unset(SPACE, F).unwrap());
    assert!(!view.stored_file_unset(SPACE, G).unwrap());
    assert_eq!(view.unset_stored_files().unwrap(), vec![(SPACE, F)]);

    view.note_stored_file_set(SPACE, F).unwrap();
    assert!(!view.stored_file_unset(SPACE, F).unwrap());
    assert!(view.unset_stored_files().unwrap().is_empty());
    // Noting the added file again keeps its record.
    view.note_stored_file_added(SPACE, F, 1065).unwrap();
    assert!(!view.stored_file_unset(SPACE, F).unwrap());
    // A file this device does not hold is not unset.
    assert!(!view.stored_file_unset(OTHER, F).unwrap());
}

#[test]
fn unset_is_an_integer_that_defaults_to_0() {
    let db = MemDb::new();
    let conn = db.connect();
    let _view = View::open(&db.0, &lock()).unwrap();
    let (kind, not_null, default): (String, bool, Option<String>) = conn
        .query_row(
            "SELECT type, \"notnull\", dflt_value FROM pragma_table_info('stored_files')
             WHERE name = 'unset'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (kind.as_str(), not_null, default.as_deref()),
        ("INTEGER", true, Some("0"))
    );
}

#[test]
fn a_database_from_before_the_column_gains_it_with_every_file_set() {
    let db = TempDb::new("stored-files-unset");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.note_stored_file_as(SPACE, F, 1000, true).unwrap();
    }
    Connection::open(&db.0)
        .unwrap()
        .execute_batch("ALTER TABLE stored_files DROP COLUMN unset")
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(
        !view.stored_file_unset(SPACE, F).unwrap(),
        "a file of a database from before was never added unset"
    );
    assert!(view.stored_file(SPACE, F).unwrap().unwrap().committed);
    assert!(view.unset_stored_files().unwrap().is_empty());
}

#[test]
fn the_files_to_upload_are_those_of_the_space_set_and_not_committed() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    // Set by a write, not committed: it goes up.
    view.note_stored_file_added(SPACE, F, 1065).unwrap();
    view.note_stored_file_set(SPACE, F).unwrap();
    // Added, but no write set it yet.
    view.note_stored_file_added(SPACE, G, 2000).unwrap();
    // Another space's file.
    view.note_stored_file(OTHER, F, 3000).unwrap();
    assert_eq!(view.stored_files_to_upload(SPACE).unwrap(), vec![F]);

    view.note_stored_file_committed(SPACE, F).unwrap();
    assert!(view.stored_files_to_upload(SPACE).unwrap().is_empty());
    assert_eq!(view.stored_files_to_upload(OTHER).unwrap(), vec![F]);
}
