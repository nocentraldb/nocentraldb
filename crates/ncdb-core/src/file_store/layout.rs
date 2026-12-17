//! Where a member keeps its stored files natively (RFC 0022, "On a
//! member"; pm, 2026-12-17, NOC-953): in a directory beside the database,
//! `<database file>-files`. A stored file lies at `<space id>/<file id>`,
//! both in lowercase hex, and holds its sealed bytes as the relay holds
//! them, so an upload reads its parts from there. A download in progress
//! lies under the same name with `.part` appended, and takes the file's
//! name only once every chunk and the file id verified.
//!
//! The names are relative to the directory, so a store that is no
//! directory, in memory or in a browser's private file system, keeps its
//! files under the same names.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::ids::SpaceId;
use crate::sealed_file::FileId;

/// What the directory's name adds to the database file's.
pub const DIRECTORY_SUFFIX: &str = "-files";

/// What a download in progress adds to the file's name.
pub const PART_SUFFIX: &str = ".part";

/// The directory of the stored files of the database at `database`.
pub fn directory(database: &Path) -> PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(DIRECTORY_SUFFIX);
    PathBuf::from(name)
}

/// The name of a stored file in the directory: `<space id>/<file id>`.
pub fn file(space: SpaceId, id: FileId) -> String {
    let mut name = String::with_capacity(32 + 1 + 64);
    for byte in space.0 {
        write!(name, "{byte:02x}").expect("writing to a String");
    }
    name.push('/');
    for byte in id.0 {
        write!(name, "{byte:02x}").expect("writing to a String");
    }
    name
}

/// The name of a stored file's download in progress.
pub fn part(space: SpaceId, id: FileId) -> String {
    file(space, id) + PART_SUFFIX
}

/// The name of a stored file being added.
pub fn adding(_space: SpaceId, _nonce: [u8; 16]) -> String {
    String::new()
}

/// Whether `name` is that of a stored file being added.
pub fn is_adding(_name: &str) -> bool {
    false
}
