//! An added file's reference and when it was added, kept in
//! `stored_files` only while no write has set the file (RFC 0022, "What it
//! records"; RFC 0006; NOC-1075): another session of the database, or a
//! core that took a browser's database over, finds the file a page added
//! by its id, and a browser deletes it 24 hours after it was added. The
//! write that sets the file clears both, so the key of a personal file
//! does not stay where a shred cannot reach it.

#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;
use ncdb_core::view::View;
use rusqlite::Connection;

use view_support::*;

const SPACE: SpaceId = SpaceId([0x61; 16]);
const OTHER: SpaceId = SpaceId([0x62; 16]);
const F: FileId = FileId([0xe1; 32]);
const G: FileId = FileId([0xe2; 32]);
const REFERENCE: &[u8] = &[0xa5, 1, 2, 3];

/// 2026-12-29T12:00:00Z, in milliseconds since the Unix epoch.
const NOON: u64 = 1_798_545_600_000;

#[test]
fn an_added_file_keeps_its_reference_and_time_until_a_write_sets_it() {
    let db = MemDb::new();
    let conn = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    view.note_stored_file_added(SPACE, F, 1065).unwrap();
    view.note_stored_file_reference(SPACE, F, REFERENCE, NOON)
        .unwrap();
    assert_eq!(
        view.unset_stored_file_reference(SPACE, F)
            .unwrap()
            .as_deref(),
        Some(REFERENCE)
    );
    assert_eq!(
        view.unset_stored_files_added().unwrap(),
        vec![(SPACE, F, Some(NOON))]
    );
    // Another space's file of the same id is not it.
    assert_eq!(view.unset_stored_file_reference(OTHER, F).unwrap(), None);

    view.note_stored_file_set(SPACE, F).unwrap();
    assert_eq!(view.unset_stored_file_reference(SPACE, F).unwrap(), None);
    assert!(view.unset_stored_files_added().unwrap().is_empty());
    let (reference, added_at): (Option<Vec<u8>>, Option<i64>) = conn
        .query_row(
            "SELECT reference, added_at FROM stored_files WHERE file_id = ?1",
            [F.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (reference, added_at),
        (None, None),
        "the write cleared both"
    );
}

#[test]
fn a_file_no_add_left_unset_keeps_no_reference() {
    let db = MemDb::new();
    let _keep = db.connect();
    let mut view = View::open(&db.0, &lock()).unwrap();
    // A file the relay sent, and one a write set already.
    view.note_stored_file_as(SPACE, G, 2000, true).unwrap();
    view.note_stored_file_reference(SPACE, G, REFERENCE, NOON)
        .unwrap();
    assert_eq!(view.unset_stored_file_reference(SPACE, G).unwrap(), None);
    view.note_stored_file_added(SPACE, F, 10).unwrap();
    view.note_stored_file_set(SPACE, F).unwrap();
    view.note_stored_file_reference(SPACE, F, REFERENCE, NOON)
        .unwrap();
    assert_eq!(view.unset_stored_file_reference(SPACE, F).unwrap(), None);
}

#[test]
fn reference_is_a_blob_and_added_at_an_integer_both_nullable() {
    let db = MemDb::new();
    let conn = db.connect();
    let _view = View::open(&db.0, &lock()).unwrap();
    let column = |name: &str| -> (String, bool) {
        conn.query_row(
            "SELECT type, \"notnull\" FROM pragma_table_info('stored_files') WHERE name = ?1",
            [name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(column("reference"), ("BLOB".to_owned(), false));
    assert_eq!(column("added_at"), ("INTEGER".to_owned(), false));
}

#[test]
fn a_database_from_before_the_columns_gains_them_and_its_unset_files_have_no_reference_or_time() {
    let db = TempDb::new("stored-files-reference");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.note_stored_file_added(SPACE, F, 1000).unwrap();
    }
    Connection::open(&db.0)
        .unwrap()
        .execute_batch(
            "ALTER TABLE stored_files DROP COLUMN reference;
             ALTER TABLE stored_files DROP COLUMN added_at;",
        )
        .unwrap();
    let view = View::open(&db.0, &lock()).unwrap();
    assert!(view.stored_file_unset(SPACE, F).unwrap());
    assert_eq!(view.unset_stored_file_reference(SPACE, F).unwrap(), None);
    assert_eq!(
        view.unset_stored_files_added().unwrap(),
        vec![(SPACE, F, None)]
    );
}

#[test]
fn opening_clears_a_reference_an_older_core_left_beside_a_set_file() {
    let db = TempDb::new("stored-files-reference-heal");
    {
        let mut view = View::open(&db.0, &lock()).unwrap();
        view.note_stored_file_added(SPACE, F, 1000).unwrap();
        view.note_stored_file_reference(SPACE, F, REFERENCE, NOON)
            .unwrap();
    }
    // An older core sets the file and knows nothing of the two columns.
    Connection::open(&db.0)
        .unwrap()
        .execute_batch("UPDATE stored_files SET unset = 0")
        .unwrap();
    let _view = View::open(&db.0, &lock()).unwrap();
    let (reference, added_at): (Option<Vec<u8>>, Option<i64>) = Connection::open(&db.0)
        .unwrap()
        .query_row(
            "SELECT reference, added_at FROM stored_files WHERE file_id = ?1",
            [F.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (reference, added_at),
        (None, None),
        "no key beside a set file"
    );
}
