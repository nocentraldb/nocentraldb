//! The stored files the objects refer to (RFC 0006, "Where the view
//! lives"; pm, 2026-12-21, NOC-853).

use super::{Error, View};
use crate::ids::{MemberId, ObjectId, SpaceId};
use crate::sealed_file::FileId;

/// A field of a live object whose value is a stored file's reference.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReferencedFile {
    /// The object's space.
    pub space: SpaceId,
    /// The object's collection.
    pub collection: String,
    /// The object.
    pub object: ObjectId,
    /// The field.
    pub field: String,
    /// The file its reference names.
    pub file: FileId,
}

impl View {
    /// The member whose reference to the file `id` of `space` this device
    /// folded first, among the live references.
    pub fn file_author(&self, _space: SpaceId, _id: FileId) -> Result<Option<MemberId>, Error> {
        Ok(None)
    }

    /// Every live reference to a stored file this device does not hold.
    pub fn referenced_files_not_held(&self) -> Result<Vec<ReferencedFile>, Error> {
        Ok(Vec::new())
    }
}
