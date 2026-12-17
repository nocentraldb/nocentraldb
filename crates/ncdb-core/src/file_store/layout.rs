//! Where a member keeps its stored files.

use std::path::{Path, PathBuf};

use crate::ids::SpaceId;
use crate::sealed_file::FileId;

/// The directory of the stored files of the database at `database`.
pub fn directory(database: &Path) -> PathBuf {
    database.to_path_buf()
}

/// The name of a stored file in the directory.
pub fn file(_space: SpaceId, _id: FileId) -> String {
    String::new()
}

/// The name of a stored file's download in progress.
pub fn part(_space: SpaceId, _id: FileId) -> String {
    String::new()
}
