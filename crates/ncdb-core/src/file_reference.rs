//! The reference of a stored file, as RFC 0022 defines it ("How a field
//! refers to a stored file"): the value of a set on a stored file's field,
//! a CBOR map of RFC 0002's canonical profile.
//!
//! ```text
//! reference (CBOR map, argument 1 of a set)
//! ├── 1 file id       32 bytes
//! ├── 2 file key      32 bytes
//! ├── 3 size          uint: the file's length in bytes, before padding
//! ├── 4 media type    text, such as "image/jpeg"; "application/octet-stream" when the app gives none
//! └── 5 name          text, optional: the file's name as the app gives it
//! ```
//!
//! Keys 6 to 63 are "must understand" and keys from 64 up "may ignore", as
//! in RFC 0004's arguments. Clearing the field writes `null`, which is no
//! reference.

use std::fmt;

use crate::cbor::Value;
use crate::keys::FileKey;
use crate::sealed_file::FileId;

/// The media type a member writes when the app gives none.
pub const DEFAULT_MEDIA_TYPE: &str = "application/octet-stream";

/// The last key of a reference a member must understand; keys above it
/// may be ignored.
pub const LAST_MUST_UNDERSTAND_KEY: u64 = 63;

/// A stored file's reference: which file, the key that opens it, and what
/// the app reads of it. Its `Debug` output hides the file key.
pub struct FileReference {
    /// The file id (key 1).
    pub id: FileId,
    /// The file key that seals the file's chunks (key 2).
    pub key: FileKey,
    /// The file's length in bytes, before padding (key 3).
    pub size: u64,
    /// The media type (key 4).
    pub media_type: String,
    /// The file's name as the app gives it (key 5), if any.
    pub name: Option<String>,
}

/// Why a value is not a reference this member reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The map carries a key 6 to 63, which a reader must understand and
    /// this one does not know.
    UnknownKey,
    /// The value is not a reference.
    NotAReference,
}

impl FileReference {
    /// The reference as a CBOR value: keys 1 to 4, and 5 when it has a name.
    pub fn to_value(&self) -> Value {
        todo!()
    }

    /// The reference's canonical CBOR.
    pub fn encode(&self) -> Vec<u8> {
        todo!()
    }

    /// The reference `value` holds.
    pub fn from_value(_value: &Value) -> Result<FileReference, Refused> {
        todo!()
    }
}

impl fmt::Debug for FileReference {
    fn fmt(&self, _f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}
