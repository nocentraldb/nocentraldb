//! The requests of stored files a member sends (RFC 0007, "Stored files";
//! RFC 0022, "At the relay"), numbered by RFC 0007's rule, and the parts
//! of `file-upload`'s answer, which is read with the rest
//! (`Answer::FileUpload`, `Answer::FileCommitted`).

use std::collections::BTreeMap;

use ncdb_core::cbor::{Key, Value};
use ncdb_core::ids::SpaceId;

use super::{Unreadable, array, field, message, text, uint};

/// The parts of `file-upload`'s answer `m`, key 3: each part's number,
/// from 0, and its URL; none when the key is absent.
pub(super) fn parts(m: &BTreeMap<Key, Value>) -> Result<Vec<(u64, String)>, Unreadable> {
    let Some(parts) = m.get(&Key::Unsigned(3)) else {
        return Ok(Vec::new());
    };
    array(parts)?
        .iter()
        .map(|part| match part {
            Value::Map(part) => Ok((uint(field(part, 1)?)?, text(field(part, 2)?)?.to_owned())),
            _ => Err(Unreadable),
        })
        .collect()
}

/// `file-upload {req, space, id, size, hashes}`: begin or resume the
/// upload of a sealed file of `size` bytes whose parts hash to `hashes`,
/// part 0 first (RFC 0007, "Stored files").
pub(crate) fn file_upload(
    req: u64,
    space: SpaceId,
    id: [u8; 32],
    size: u64,
    hashes: &[[u8; 32]],
) -> Vec<u8> {
    message(
        "file-upload",
        Some(req),
        vec![
            Value::Bytes(space.0.to_vec()),
            Value::Bytes(id.to_vec()),
            Value::Unsigned(size),
            Value::Array(
                hashes
                    .iter()
                    .map(|hash| Value::Bytes(hash.to_vec()))
                    .collect(),
            ),
        ],
    )
}

/// `file-commit {req, space, id}`: finish the upload of a file.
pub(crate) fn file_commit(req: u64, space: SpaceId, id: [u8; 32]) -> Vec<u8> {
    message(
        "file-commit",
        Some(req),
        vec![Value::Bytes(space.0.to_vec()), Value::Bytes(id.to_vec())],
    )
}

/// `file-fetch {req, space, id}`: a URL that serves a committed file.
pub(crate) fn file_fetch(req: u64, space: SpaceId, id: [u8; 32]) -> Vec<u8> {
    message(
        "file-fetch",
        Some(req),
        vec![Value::Bytes(space.0.to_vec()), Value::Bytes(id.to_vec())],
    )
}

/// `file-copy {req, from, to, id}`: copy the committed file `id` of
/// `from`'s store into `to`'s (RFC 0007, "Stored files").
// The move sends it (NOC-954); until then only the test does.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn file_copy(req: u64, from: SpaceId, to: SpaceId, id: [u8; 32]) -> Vec<u8> {
    message(
        "file-copy",
        Some(req),
        vec![
            Value::Bytes(from.0.to_vec()),
            Value::Bytes(to.0.to_vec()),
            Value::Bytes(id.to_vec()),
        ],
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "files_tests.rs"]
mod tests;
