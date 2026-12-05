//! An inline file, the value of an `nc.file({ inline: true })` field (RFC
//! 0022, "The inline file"; Carsten, 2026-12-05, NOC-804): at most 256 KiB,
//! in the log, so every member of the space holds it. The SDK cuts it into
//! RFC 0004's blocks of 64 KiB on write and joins them on read.

use std::collections::BTreeMap;
use std::fmt;

use ncdb_core::basic::{INLINE_FILE_BLOCK, INLINE_FILE_LIMIT};
use ncdb_core::cbor::{Key, Value};

use crate::error::{Error, ErrorCode};

/// The keys of an inline file's map (RFC 0004, "Inline files").
const BLOCKS: u64 = 1;
const SIZE: u64 = 2;
const MEDIA_TYPE: u64 = 3;
const NAME: u64 = 4;

/// The media type of a file whose app gives none (RFC 0022, "The inline
/// file").
pub(crate) const DEFAULT_MEDIA_TYPE: &str = "application/octet-stream";

/// An inline file: its bytes, its name if it has one, and its media type.
/// Made with [`InlineFile::new`], which refuses more than 256 KiB, written
/// with `Value::from`, read with `get::<InlineFile>`. Its fields can change
/// after `new`, so a write checks the size again. Its `Debug` output names
/// only the size: the bytes and the name are content.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineFile {
    /// The file's bytes.
    pub bytes: Vec<u8>,
    /// The file's name as the app gives it, such as `"whiteboard.webp"`.
    pub name: Option<String>,
    /// The file's media type, such as `"image/webp"`.
    pub media_type: String,
}

impl InlineFile {
    /// The file `bytes` of the media type `media_type`, with no name. More
    /// than 256 KiB is `FileTooLarge`.
    pub fn new(
        bytes: impl Into<Vec<u8>>,
        media_type: impl Into<String>,
    ) -> Result<InlineFile, Error> {
        let file = InlineFile {
            bytes: bytes.into(),
            name: None,
            media_type: media_type.into(),
        };
        file.check()?;
        Ok(file)
    }

    /// The same file, named `name`.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> InlineFile {
        self.name = Some(name.into());
        self
    }

    /// The file's length in bytes.
    pub fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    /// `FileTooLarge` when the file is larger than 256 KiB.
    pub(crate) fn check(&self) -> Result<(), Error> {
        if self.bytes.len() <= INLINE_FILE_LIMIT {
            return Ok(());
        }
        Err(Error::new(
            ErrorCode::FileTooLarge,
            crate::texts::error::file_too_large(INLINE_FILE_LIMIT, self.bytes.len()),
        ))
    }

    /// The file as RFC 0004's map: its blocks of 64 KiB, the last one
    /// shorter and an empty file one empty block, its size, its media
    /// type and its name.
    pub(crate) fn to_cbor(&self) -> Value {
        let blocks: Vec<Value> = if self.bytes.is_empty() {
            vec![Value::Bytes(Vec::new())]
        } else {
            self.bytes
                .chunks(INLINE_FILE_BLOCK)
                .map(|block| Value::Bytes(block.to_vec()))
                .collect()
        };
        let mut map = BTreeMap::new();
        map.insert(Key::Unsigned(BLOCKS), Value::Array(blocks));
        map.insert(Key::Unsigned(SIZE), Value::Unsigned(self.size()));
        map.insert(
            Key::Unsigned(MEDIA_TYPE),
            Value::Text(self.media_type.clone()),
        );
        if let Some(name) = &self.name {
            map.insert(Key::Unsigned(NAME), Value::Text(name.clone()));
        }
        Value::Map(map)
    }

    /// The file a map in RFC 0004's form holds, its blocks joined. The
    /// caller checked the form with the field's kind.
    pub(crate) fn from_cbor(value: &Value) -> Option<InlineFile> {
        let Value::Map(map) = value else {
            return None;
        };
        let Some(Value::Array(blocks)) = map.get(&Key::Unsigned(BLOCKS)) else {
            return None;
        };
        let mut bytes = Vec::new();
        for block in blocks {
            let Value::Bytes(block) = block else {
                return None;
            };
            bytes.extend_from_slice(block);
        }
        let text = |key| match map.get(&Key::Unsigned(key)) {
            Some(Value::Text(text)) => Some(text.clone()),
            _ => None,
        };
        Some(InlineFile {
            bytes,
            name: text(NAME),
            media_type: text(MEDIA_TYPE)?,
        })
    }
}

impl fmt::Debug for InlineFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InlineFile")
            .field("size", &self.bytes.len())
            .finish_non_exhaustive()
    }
}
