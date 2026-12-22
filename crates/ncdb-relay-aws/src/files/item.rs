//! The items of the spaces' file stores on AWS (RFC 0007, "Tables and
//! keys"; NOC-852), as the backend writes and reads them.
//!
//! - **An upload** is an item in `uploads` under [`file_upload_key`]: the
//!   space, the member that began it, the sealed file's size, each part's
//!   SHA-256 hash in order as one byte string, when it began, the S3
//!   multipart upload it fills (`upload_id`) and `ttl`, 7 days after it
//!   began.
//! - **A committed file** is an item in `files` under its space and id: its
//!   size, its uploader and when it was committed. While S3 has not yet
//!   completed the file's multipart upload, the item also names that
//!   upload (`upload_id`); while S3 has not yet copied the file from
//!   another space, the item names that space (`copy_from`); and while it
//!   waits for either, it names the identity whose count the file raised
//!   (`identity`), which taking the file back lowers. A store that finds
//!   such an item finishes the step before it serves the file.

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::FILE_UPLOAD_KEPT_FOR;
use ncdb_relay::store::file::{FileUpload, StoredFile};
use ncdb_relay::store::{FileId, StoreError};

use crate::file_upload_key;
use crate::item::{Item, b, get_b, get_id, get_n, get_s, n, ttl};
use crate::schema::attr;

const UPLOADS: &str = "uploads";
const FILES: &str = "files";

/// An upload as its item holds it, with the multipart upload it fills.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Begun {
    pub upload: FileUpload,
    pub upload_id: String,
}

/// The step a committed file's item waits for, while S3 has not done it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pending {
    /// S3 is to complete the multipart upload `upload_id` into the file's
    /// object; the file counts for `identity`.
    Complete {
        upload_id: String,
        identity: [u8; 32],
    },
    /// S3 is to copy the file's object from the space `from`; the file
    /// counts for `identity`.
    Copy { from: SpaceId, identity: [u8; 32] },
}

fn s(text: &str) -> AttributeValue {
    AttributeValue::S(text.to_owned())
}

/// The `uploads` item of `upload` of `id` in `space`, which fills the
/// multipart upload `upload_id`.
pub(crate) fn upload_item(
    space: SpaceId,
    id: FileId,
    upload: &FileUpload,
    upload_id: &str,
) -> Item {
    Item::from([
        (attr::ID.to_owned(), b(&file_upload_key(space, id))),
        (attr::SPACE.to_owned(), b(&space.0)),
        (attr::MEMBER.to_owned(), b(&upload.member.0)),
        (attr::SIZE.to_owned(), n(upload.size)),
        (attr::HASHES.to_owned(), b(&upload.hashes.concat())),
        (attr::BEGAN_AT.to_owned(), n(upload.began_at)),
        (attr::UPLOAD_ID.to_owned(), s(upload_id)),
        (
            attr::TTL.to_owned(),
            ttl(upload.began_at.saturating_add(FILE_UPLOAD_KEPT_FOR)),
        ),
    ])
}

/// An upload from its `uploads` item.
pub(crate) fn upload_of(item: &Item) -> Result<Begun, StoreError> {
    let hashes = get_b(item, UPLOADS, attr::HASHES)?;
    let (chunks, rest) = hashes.as_chunks::<32>();
    if chunks.is_empty() || !rest.is_empty() {
        return Err(StoreError(format!(
            "an item of {UPLOADS} has no valid hashes"
        )));
    }
    let upload = FileUpload {
        member: MemberId(get_id(item, UPLOADS, attr::MEMBER)?),
        size: get_n(item, UPLOADS, attr::SIZE)?,
        hashes: chunks.to_vec(),
        began_at: get_n(item, UPLOADS, attr::BEGAN_AT)?,
    };
    let upload_id = get_s(item, attr::UPLOAD_ID)
        .ok_or_else(|| StoreError(format!("an item of {UPLOADS} has no valid upload_id")))?
        .to_owned();
    Ok(Begun { upload, upload_id })
}

/// The `files` item of `file`, committed as `id` of `space`, with the step
/// it waits for, if any.
pub(crate) fn file_item(
    space: SpaceId,
    id: FileId,
    file: &StoredFile,
    pending: Option<&Pending>,
) -> Item {
    let mut item = Item::from([
        (attr::SPACE.to_owned(), b(&space.0)),
        (attr::ID.to_owned(), b(&id.0)),
        (attr::SIZE.to_owned(), n(file.size)),
        (attr::UPLOADER.to_owned(), b(&file.uploader.0)),
        (attr::COMMITTED_AT.to_owned(), n(file.committed_at)),
    ]);
    match pending {
        Some(Pending::Complete {
            upload_id,
            identity,
        }) => {
            item.insert(attr::UPLOAD_ID.to_owned(), s(upload_id));
            item.insert(attr::IDENTITY.to_owned(), b(identity));
        }
        Some(Pending::Copy { from, identity }) => {
            item.insert(attr::COPY_FROM.to_owned(), b(&from.0));
            item.insert(attr::IDENTITY.to_owned(), b(identity));
        }
        None => {}
    }
    item
}

/// A committed file from its `files` item, with the step it waits for.
pub(crate) fn file_of(item: &Item) -> Result<(StoredFile, Option<Pending>), StoreError> {
    let file = StoredFile {
        size: get_n(item, FILES, attr::SIZE)?,
        uploader: MemberId(get_id(item, FILES, attr::UPLOADER)?),
        committed_at: get_n(item, FILES, attr::COMMITTED_AT)?,
    };
    let pending = if let Some(upload_id) = get_s(item, attr::UPLOAD_ID) {
        Some(Pending::Complete {
            upload_id: upload_id.to_owned(),
            identity: get_id(item, FILES, attr::IDENTITY)?,
        })
    } else if item.contains_key(attr::COPY_FROM) {
        Some(Pending::Copy {
            from: SpaceId(get_id(item, FILES, attr::COPY_FROM)?),
            identity: get_id(item, FILES, attr::IDENTITY)?,
        })
    } else {
        None
    };
    Ok((file, pending))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: SpaceId = SpaceId([0x5a; 16]);
    const FILE: FileId = FileId([0x6b; 32]);

    #[test]
    fn an_upload_item_reads_back_as_written_under_its_key() {
        let upload = FileUpload {
            member: MemberId([1; 32]),
            size: (8 << 20) + 5,
            hashes: vec![[2; 32], [3; 32]],
            began_at: 1_700_000_000_000,
        };
        let item = upload_item(SPACE, FILE, &upload, "an-upload");
        assert_eq!(item.get(attr::ID), Some(&b(&file_upload_key(SPACE, FILE))));
        assert_eq!(
            item.get(attr::HASHES),
            Some(&b(&[[2; 32], [3; 32]].concat()))
        );
        assert_eq!(
            item.get(attr::TTL),
            Some(&ttl(1_700_000_000_000 + FILE_UPLOAD_KEPT_FOR))
        );
        let begun = upload_of(&item).unwrap();
        assert_eq!(
            begun,
            Begun {
                upload,
                upload_id: "an-upload".into()
            }
        );
    }

    #[test]
    fn hashes_that_are_no_whole_number_of_hashes_are_refused() {
        let upload = FileUpload {
            member: MemberId([1; 32]),
            size: 1,
            hashes: vec![[2; 32]],
            began_at: 1,
        };
        let mut item = upload_item(SPACE, FILE, &upload, "u");
        item.insert(attr::HASHES.to_owned(), b(&[0; 33]));
        assert!(upload_of(&item).is_err());
        item.insert(attr::HASHES.to_owned(), b(&[]));
        assert!(upload_of(&item).is_err());
    }

    #[test]
    fn a_file_item_reads_back_with_the_step_it_waits_for() {
        let file = StoredFile {
            size: 300,
            uploader: MemberId([4; 32]),
            committed_at: 1_700_000_000_123,
        };
        let identity = [7; 32];
        for pending in [
            None,
            Some(Pending::Complete {
                upload_id: "an-upload".into(),
                identity,
            }),
            Some(Pending::Copy {
                from: SpaceId([0x5b; 16]),
                identity,
            }),
        ] {
            let item = file_item(SPACE, FILE, &file, pending.as_ref());
            assert_eq!(item.get(attr::SPACE), Some(&b(&SPACE.0)));
            assert_eq!(item.get(attr::ID), Some(&b(&FILE.0)));
            let charged = pending.is_some().then(|| b(&identity));
            assert_eq!(item.get(attr::IDENTITY), charged.as_ref());
            assert_eq!(file_of(&item).unwrap(), (file, pending));
        }
    }
}
