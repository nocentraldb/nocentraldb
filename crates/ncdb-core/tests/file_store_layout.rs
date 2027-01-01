//! Where a member keeps its stored files natively (RFC 0022, "On a
//! member"; pm, 2026-12-17, NOC-953): in a directory beside the database,
//! `<database file>-files`, each file under `<space id>/<file id>` in
//! lowercase hex, holding its sealed bytes as the relay holds them, and a
//! download in progress under the same name with `.part` appended. A file
//! being added, whose id is known only once it is sealed, lies at
//! `<space id>/<16 random bytes>.adding` until then. In a browser the
//! files lie in OPFS under `.nocentraldb-files/<database name>`, by the
//! same names (pm, 2026-12-29, NOC-853).

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::path::{Path, PathBuf};

use ncdb_core::file_store::layout;
use ncdb_core::ids::SpaceId;
use ncdb_core::sealed_file::FileId;

const SPACE: SpaceId = SpaceId([
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0xff,
]);
const FILE: FileId = FileId([0xab; 32]);

#[test]
fn the_files_lie_in_a_directory_beside_the_database() {
    assert_eq!(
        layout::directory(Path::new("/data/app/notes.sqlite")),
        PathBuf::from("/data/app/notes.sqlite-files")
    );
}

#[test]
fn in_a_browser_the_files_lie_in_a_hidden_folder_of_the_database_s_name() {
    assert_eq!(layout::BROWSER_ROOT, ".nocentraldb-files");
    assert_eq!(
        layout::browser_directory("default"),
        ".nocentraldb-files/default"
    );
    assert_eq!(
        layout::browser_directory("notes_2-a"),
        ".nocentraldb-files/notes_2-a"
    );
}

#[test]
fn a_file_lies_under_its_space_and_its_id_in_lowercase_hex() {
    let name = layout::file(SPACE, FILE);
    assert_eq!(
        name,
        format!("000102030405060708090a0b0c0d0eff/{}", "ab".repeat(32))
    );
    assert_eq!(layout::part(SPACE, FILE), format!("{name}.part"));
}

#[test]
fn a_file_being_added_lies_under_its_space_by_a_random_name() {
    let name = layout::adding(SPACE, [0x5c; 16]);
    assert_eq!(
        name,
        format!(
            "000102030405060708090a0b0c0d0eff/{}.adding",
            "5c".repeat(16)
        )
    );
    assert!(layout::is_adding(&name));
    assert!(!layout::is_adding(&layout::part(SPACE, FILE)));
    assert!(!layout::is_adding(&layout::file(SPACE, FILE)));
}
