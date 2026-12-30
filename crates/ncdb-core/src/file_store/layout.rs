//! Where a member keeps its stored files natively (RFC 0022, "On a
//! member"; pm, 2026-12-17, NOC-953): in a directory beside the database,
//! `<database file>-files`. A stored file lies at `<space id>/<file id>`,
//! both in lowercase hex, and holds its sealed bytes as the relay holds
//! them, so an upload reads its parts from there. A download in progress
//! lies under the same name with `.part` appended, and takes the file's
//! name only once every chunk and the file id verified. A file being added
//! lies at `<space id>/<16 random bytes>.adding` until it is sealed, then
//! takes its own name; a store removes a leftover one on its next open.
//!
//! In a browser the directory is the folder `.nocentraldb-files/<name>`
//! in the origin's private file system (OPFS), `<name>` the database's
//! name, and holds the same names (pm, 2026-12-29, NOC-853). The root of
//! OPFS belongs to the whole origin, the app's own folders among them, so
//! the folder is a hidden one of NoCentralDB's, as SQLite's pool is
//! `.opfs-sahpool`.
//!
//! The names are relative to the directory.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::ids::SpaceId;
use crate::sealed_file::FileId;

/// What the directory's name adds to the database file's.
pub const DIRECTORY_SUFFIX: &str = "-files";

/// The folder in a browser's OPFS root that holds the stored files of
/// every database of the origin, each in a folder of its name.
pub const BROWSER_ROOT: &str = ".nocentraldb-files";

/// The folder in a browser's OPFS that holds the stored files of the
/// database named `name`: `.nocentraldb-files/<name>`. The name is one RFC
/// 0006 allows, 1 to 64 characters of `a`–`z`, `0`–`9`, `-` and `_`, so
/// it is a single path segment.
pub fn browser_directory(name: &str) -> String {
    format!("{BROWSER_ROOT}/{name}")
}

/// What a download in progress adds to the file's name.
pub const PART_SUFFIX: &str = ".part";

/// What ends the name of a stored file being added.
pub const ADDING_SUFFIX: &str = ".adding";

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

/// The name of a stored file being added: `<space id>/<nonce>.adding`, the
/// nonce 16 random bytes in lowercase hex. A file's id is known only once
/// its last chunk is sealed, so `space.files.add` seals it under this name
/// and then gives it the file's own name (pm, 2026-12-17, NOC-953).
pub fn adding(space: SpaceId, nonce: [u8; 16]) -> String {
    let mut name = String::with_capacity(32 + 1 + 32 + ADDING_SUFFIX.len());
    for byte in space.0 {
        write!(name, "{byte:02x}").expect("writing to a String");
    }
    name.push('/');
    for byte in nonce {
        write!(name, "{byte:02x}").expect("writing to a String");
    }
    name + ADDING_SUFFIX
}

/// Whether `name` is that of a stored file being added, which a store
/// removes when it finds one left over on its next open.
pub fn is_adding(name: &str) -> bool {
    name.ends_with(ADDING_SUFFIX)
}
