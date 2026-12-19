//! The requests of stored files (RFC 0007, "Stored files"; RFC 0022, "At
//! the relay") as bytes, numbered by RFC 0007's rule. A space id is 16
//! bytes, a file id and each part's SHA-256 hash 32. A part of
//! `file-upload`'s answer is `{1: n, 2: url}`, n counting the sealed file's
//! parts from 0, as RFC 0022's format numbers them.

use ncdb_core::cbor::{self, Value};
use ncdb_core::ids::SpaceId;

use super::{Fields, MAX_MESSAGE, map, message, unsigned};
use crate::store::FileId;

/// A request of stored files a member sends.
#[derive(Debug, PartialEq, Eq)]
pub enum FileRequest {
    /// `file-upload {req, space, id, size, hashes}`: begin or resume the
    /// upload of a sealed file of `size` bytes whose parts hash to
    /// `hashes`, in order.
    Upload {
        /// The request id.
        req: u64,
        /// The space whose store takes the file.
        space: SpaceId,
        /// The file id.
        id: FileId,
        /// The sealed file's size in bytes.
        size: u64,
        /// Each part's SHA-256 hash, part 0 first.
        hashes: Vec<[u8; 32]>,
    },
    /// `file-commit {req, space, id}`: finish an upload.
    Commit {
        /// The request id.
        req: u64,
        /// The space.
        space: SpaceId,
        /// The file id.
        id: FileId,
    },
    /// `file-fetch {req, space, id}`: a URL that serves a committed file.
    Fetch {
        /// The request id.
        req: u64,
        /// The space.
        space: SpaceId,
        /// The file id.
        id: FileId,
    },
    /// `file-copy {req, from, to, id}`: copy a committed file of `from`'s
    /// store into `to`'s.
    Copy {
        /// The request id.
        req: u64,
        /// The space whose store holds the file.
        from: SpaceId,
        /// The space whose store takes it.
        to: SpaceId,
        /// The file id.
        id: FileId,
    },
}

impl FileRequest {
    /// The request id.
    pub fn req(&self) -> u64 {
        match self {
            FileRequest::Upload { req, .. }
            | FileRequest::Commit { req, .. }
            | FileRequest::Fetch { req, .. }
            | FileRequest::Copy { req, .. } => *req,
        }
    }

    /// The request's type, as its message names it.
    pub fn kind(&self) -> &'static str {
        match self {
            FileRequest::Upload { .. } => "file-upload",
            FileRequest::Commit { .. } => "file-commit",
            FileRequest::Fetch { .. } => "file-fetch",
            FileRequest::Copy { .. } => "file-copy",
        }
    }
}

/// The request of a stored-file type, from its fields; none for another
/// type, or when a field is missing or of the wrong shape.
pub(super) fn read(kind: &str, req: Option<u64>, fields: &mut Fields) -> Option<FileRequest> {
    Some(match kind {
        "file-upload" => {
            let space = SpaceId(fields.array(3)?);
            let id = FileId(fields.array(4)?);
            let size = unsigned(fields.take(5)?)?;
            let Value::Array(items) = fields.take(6)? else {
                return None;
            };
            let hashes = items
                .into_iter()
                .map(|item| match item {
                    Value::Bytes(hash) => hash.try_into().ok(),
                    _ => None,
                })
                .collect::<Option<_>>()?;
            FileRequest::Upload {
                req: req?,
                space,
                id,
                size,
                hashes,
            }
        }
        "file-commit" => FileRequest::Commit {
            req: req?,
            space: SpaceId(fields.array(3)?),
            id: FileId(fields.array(4)?),
        },
        "file-fetch" => FileRequest::Fetch {
            req: req?,
            space: SpaceId(fields.array(3)?),
            id: FileId(fields.array(4)?),
        },
        "file-copy" => FileRequest::Copy {
            req: req?,
            from: SpaceId(fields.array(3)?),
            to: SpaceId(fields.array(4)?),
            id: FileId(fields.array(5)?),
        },
        _ => return None,
    })
}

/// A part of `file-upload`'s answer: its number and the URL that takes it.
#[derive(Clone, PartialEq, Eq)]
pub struct Part {
    /// The part's number, from 0.
    pub n: u64,
    /// The URL that takes its bytes.
    pub url: String,
}

impl std::fmt::Debug for Part {
    /// Never the URL, which is a capability: the part's number.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Part({})", self.n)
    }
}

/// `file-upload {req, parts}` with as many of `parts` as fit into one
/// message, and how many that is; the first always does (pm, 2026-12-07,
/// NOC-850). The member uploads them and asks again for the rest.
pub fn file_upload_parts(req: u64, parts: &[Part]) -> (Vec<u8>, usize) {
    let encode = |parts: &[Part]| {
        let parts = parts
            .iter()
            .map(|part| {
                map(vec![
                    (1, Value::Unsigned(part.n)),
                    (2, Value::Text(part.url.clone())),
                ])
            })
            .collect();
        message("file-upload", Some(req), vec![(3, Value::Array(parts))])
    };
    // The empty answer, plus the longest an array's length can grow (9
    // bytes), plus each part's encoding.
    let mut size = encode(&[]).len() + 8;
    let mut fit = 0;
    for part in parts {
        size += cbor::encode(&map(vec![
            (1, Value::Unsigned(part.n)),
            (2, Value::Text(part.url.clone())),
        ]))
        .len();
        if fit > 0 && size > MAX_MESSAGE {
            break;
        }
        fit += 1;
    }
    (encode(&parts[..fit]), fit)
}

/// `file-upload {req, stored: true}`: the space's store holds the file.
pub fn file_upload_stored(req: u64) -> Vec<u8> {
    message("file-upload", Some(req), vec![(4, Value::Bool(true))])
}

/// `file-commit {req}`.
pub fn file_commit(req: u64) -> Vec<u8> {
    message("file-commit", Some(req), Vec::new())
}

/// `file-fetch {req, url, size}`: a URL that serves the sealed file, and
/// its size.
pub fn file_fetch(req: u64, url: &str, size: u64) -> Vec<u8> {
    message(
        "file-fetch",
        Some(req),
        vec![(3, Value::Text(url.to_owned())), (4, Value::Unsigned(size))],
    )
}

/// `file-copy {req}`.
pub fn file_copy(req: u64) -> Vec<u8> {
    message("file-copy", Some(req), Vec::new())
}
