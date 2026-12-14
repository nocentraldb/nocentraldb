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
//!
//! Choices inside the core: a map with an unknown key 6 to 63 is refused as
//! [`Refused::UnknownKey`] even when a known key does not read, since a
//! newer writer may have changed what the known keys mean; a size above
//! [`LARGEST`], 1 GiB, names no file a member can seal, so it is no
//! reference; and key 0, like any key that is not an unsigned integer, is
//! no reference either, as for an inline file's map.

use std::collections::BTreeMap;
use std::fmt;

use crate::cbor::{self, Key, Value};
use crate::keys::FileKey;
use crate::sealed_file::{FileId, LARGEST};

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
        let mut map = BTreeMap::new();
        map.insert(Key::Unsigned(1), Value::Bytes(self.id.0.to_vec()));
        map.insert(Key::Unsigned(2), Value::Bytes(self.key.bytes().to_vec()));
        map.insert(Key::Unsigned(3), Value::Unsigned(self.size));
        map.insert(Key::Unsigned(4), Value::Text(self.media_type.clone()));
        if let Some(name) = &self.name {
            map.insert(Key::Unsigned(5), Value::Text(name.clone()));
        }
        Value::Map(map)
    }

    /// The reference's canonical CBOR.
    pub fn encode(&self) -> Vec<u8> {
        cbor::encode(&self.to_value())
    }

    /// The reference `value` holds.
    ///
    /// Refuses a value that is not a map of unsigned keys with keys 1 to 4
    /// in their forms: 32 bytes, 32 bytes, a size of at most [`LARGEST`]
    /// and text, and key 5, if any, as text. A key from 64 up is ignored.
    pub fn from_value(value: &Value) -> Result<FileReference, Refused> {
        let Value::Map(map) = value else {
            return Err(Refused::NotAReference);
        };
        let must_understand = 6..=LAST_MUST_UNDERSTAND_KEY;
        if map
            .keys()
            .any(|key| matches!(key, Key::Unsigned(k) if must_understand.contains(k)))
        {
            return Err(Refused::UnknownKey);
        }
        let (mut id, mut key, mut size, mut media_type, mut name) = (None, None, None, None, None);
        for (k, v) in map {
            match (k, v) {
                (Key::Unsigned(1), Value::Bytes(b)) => id = Some(FileId(thirty_two(b)?)),
                (Key::Unsigned(2), Value::Bytes(b)) => {
                    key = Some(FileKey::from_bytes(thirty_two(b)?))
                }
                (Key::Unsigned(3), Value::Unsigned(n)) if *n <= LARGEST => size = Some(*n),
                (Key::Unsigned(4), Value::Text(t)) => media_type = Some(t.clone()),
                (Key::Unsigned(5), Value::Text(t)) => name = Some(t.clone()),
                (Key::Unsigned(k), _) if *k > LAST_MUST_UNDERSTAND_KEY => {}
                _ => return Err(Refused::NotAReference),
            }
        }
        match (id, key, size, media_type) {
            (Some(id), Some(key), Some(size), Some(media_type)) => Ok(FileReference {
                id,
                key,
                size,
                media_type,
                name,
            }),
            _ => Err(Refused::NotAReference),
        }
    }
}

/// The 32 bytes of an id or a key, or no reference.
fn thirty_two(bytes: &[u8]) -> Result<[u8; 32], Refused> {
    bytes.try_into().map_err(|_| Refused::NotAReference)
}

impl fmt::Debug for FileReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileReference")
            .field("id", &self.id)
            .field("key", &self.key)
            .field("size", &self.size)
            .field("media_type", &self.media_type)
            .field("name", &self.name)
            .finish()
    }
}
