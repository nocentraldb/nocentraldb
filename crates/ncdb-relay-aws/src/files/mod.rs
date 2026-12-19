//! The spaces' file stores on AWS (RFC 0007, "Stored files", "How stored
//! files go to S3"; NOC-852). The relay core runs every check; this module
//! only stores.
//!
//! - **An upload** is an item in `uploads` under [`file_upload_key`], with
//!   its member, size, parts' hashes, when it began, the S3 multipart
//!   upload it fills under [`file_key`] (`upload_id`) and `ttl`, 7 days
//!   after it began. The parts go straight into that multipart upload
//!   through presigned `UploadPart` URLs, each under the SHA-256 checksum
//!   the member announced; the store reads them back with `ListParts`.
//! - **A committed file** is an item in `files` under its space and id,
//!   with its size, uploader and when it was committed. The space's item
//!   in `spaces` counts the space's stored bytes, and the identity's item
//!   under [`usage_key`] the stored bytes of the spaces it created, both
//!   as `file_bytes`.
//!
//! Choices inside the core (NOC-852):
//!
//! - A commit records the file, ends the upload and raises both counts in
//!   one `TransactWriteItems`, on the condition that the file is not
//!   recorded yet and the identity's count stays within its limit; only
//!   then does it complete the multipart upload. If S3 refuses to complete
//!   it, a second transaction takes the record back and restores the
//!   upload, so the commit changes nothing and the member commits again.
//!   A copy is the same, with S3's `CopyObject` in place of the completion.
//! - A takeover begins a new multipart upload, replaces the item on the
//!   condition that it still names the upload taken over, and then aborts
//!   the old multipart upload.
//! - Beginning an upload first drops the uploads begun at or before the
//!   stale time, with their multipart uploads; the bucket's lifecycle rule
//!   aborts what no begin reached, and `ttl` deletes the items.

mod commit;
// Used from the next change on (NOC-852).
#[allow(dead_code)]
mod item;
mod upload;

use std::collections::BTreeMap;
use std::future::Future;

use aws_sdk_dynamodb::types::AttributeValue;
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::store::file::{Charge, FileStore, FileUpload, HeldPart, Recorded, StoredFile};
use ncdb_relay::store::{FileId, StoreError, Token};

use crate::item::{Item, b, failed, get_b, get_id, get_n, get_s};
use crate::schema::attr;
use crate::{Aws, AwsStore, file_upload_key, usage_key};

const UPLOADS: &str = "uploads";
const FILES: &str = "files";

/// An upload as its item holds it, with its multipart upload.
#[derive(Clone, Debug)]
pub(crate) struct Begun {
    pub upload: FileUpload,
    pub upload_id: String,
}

/// The upload item of `id` in `space`, read consistently.
pub(crate) async fn upload_item(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<Option<Item>, StoreError> {
    let got = aws
        .db
        .get_item()
        .table_name(&aws.names.uploads)
        .key(attr::ID, b(&file_upload_key(space, id)))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a file upload"))?;
    Ok(got.item)
}

/// An upload from its item.
pub(crate) fn upload_of(item: &Item) -> Result<Begun, StoreError> {
    let hashes = get_b(item, UPLOADS, attr::HASHES)?;
    if hashes.is_empty() || hashes.len() % 32 != 0 {
        return Err(StoreError(format!(
            "an item of {UPLOADS} has no valid hashes"
        )));
    }
    let upload = FileUpload {
        member: MemberId(get_id(item, UPLOADS, attr::MEMBER)?),
        size: get_n(item, UPLOADS, attr::SIZE)?,
        hashes: hashes.as_chunks::<32>().0.to_vec(),
        began_at: get_n(item, UPLOADS, attr::BEGAN_AT)?,
    };
    let upload_id = get_s(item, attr::UPLOAD_ID)
        .ok_or_else(|| StoreError(format!("an item of {UPLOADS} has no valid upload_id")))?
        .to_owned();
    Ok(Begun { upload, upload_id })
}

/// The recorded upload of `id` in `space`, with its multipart upload.
pub(crate) async fn begun(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<Option<Begun>, StoreError> {
    upload_item(aws, space, id)
        .await?
        .map(|item| upload_of(&item))
        .transpose()
}

/// The `files` item of `id` in `space`, read consistently.
async fn stored_file(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<Option<StoredFile>, StoreError> {
    let got = aws
        .db
        .get_item()
        .table_name(&aws.names.files)
        .key(attr::SPACE, b(&space.0))
        .key(attr::ID, b(&id.0))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read a stored file"))?;
    let Some(item) = got.item else {
        return Ok(None);
    };
    Ok(Some(StoredFile {
        size: get_n(&item, FILES, attr::SIZE)?,
        uploader: MemberId(get_id(&item, FILES, attr::UPLOADER)?),
        committed_at: get_n(&item, FILES, attr::COMMITTED_AT)?,
    }))
}

/// The `file_bytes` of the `spaces` item under `key`, 0 without one.
async fn bytes_of(aws: &Aws, key: Vec<u8>) -> Result<u64, StoreError> {
    let got = aws
        .db
        .get_item()
        .table_name(&aws.names.spaces)
        .key(attr::SPACE, b(&key))
        .consistent_read(true)
        .send()
        .await
        .map_err(failed("read stored bytes"))?;
    match got.item {
        Some(item) if item.contains_key(attr::FILE_BYTES) => {
            get_n(&item, "spaces", attr::FILE_BYTES)
        }
        _ => Ok(0),
    }
}

impl AwsStore {
    /// The S3 multipart upload that the recorded upload of `id` into
    /// `space`'s store fills, which a part's presigned URL names; none
    /// while no upload is recorded.
    pub fn file_upload_id(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<Option<String>, StoreError>> + Send + use<> {
        self.run(move |aws| async move { Ok(begun(&aws, space, id).await?.map(|r| r.upload_id)) })
    }
}

impl FileStore for AwsStore {
    fn stored_file(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<Option<StoredFile>, StoreError>> + Send {
        self.run(move |aws| async move { stored_file(&aws, space, id).await })
    }

    fn file_upload(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<Option<FileUpload>, StoreError>> + Send {
        self.run(move |aws| async move { Ok(begun(&aws, space, id).await?.map(|r| r.upload)) })
    }

    fn begin_file_upload(
        &self,
        space: SpaceId,
        id: FileId,
        upload: FileUpload,
        stale: u64,
    ) -> impl Future<Output = Result<FileUpload, StoreError>> + Send {
        self.run(move |aws| async move { upload::begin(&aws, space, id, upload, stale).await })
    }

    fn take_over_file_upload(
        &self,
        space: SpaceId,
        id: FileId,
        from: &FileUpload,
        to: FileUpload,
    ) -> impl Future<Output = Result<FileUpload, StoreError>> + Send {
        let from = from.clone();
        self.run(move |aws| async move { upload::take_over(&aws, space, id, from, to).await })
    }

    fn held_parts(
        &self,
        space: SpaceId,
        id: FileId,
    ) -> impl Future<Output = Result<BTreeMap<u64, HeldPart>, StoreError>> + Send {
        self.run(move |aws| async move {
            match begun(&aws, space, id).await? {
                Some(begun) => upload::held_parts(&aws, space, id, &begun.upload_id).await,
                None => Ok(BTreeMap::new()),
            }
        })
    }

    fn commit_file(
        &self,
        space: SpaceId,
        id: FileId,
        file: StoredFile,
        charge: Charge,
    ) -> impl Future<Output = Result<Recorded, StoreError>> + Send {
        self.run(move |aws| async move { commit::commit(&aws, space, id, file, charge).await })
    }

    fn copy_file(
        &self,
        from: SpaceId,
        to: SpaceId,
        id: FileId,
        file: StoredFile,
        charge: Charge,
    ) -> impl Future<Output = Result<Recorded, StoreError>> + Send {
        self.run(move |aws| async move { commit::copy(&aws, from, to, id, file, charge).await })
    }

    fn file_usage(
        &self,
        identity: [u8; 32],
    ) -> impl Future<Output = Result<u64, StoreError>> + Send {
        self.run(move |aws| async move { bytes_of(&aws, usage_key(identity)).await })
    }

    fn space_file_bytes(
        &self,
        space: SpaceId,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send {
        self.run(move |aws| async move { bytes_of(&aws, space.0.to_vec()).await })
    }

    /// Behind API Gateway the part URLs are presigned S3 URLs: nothing to
    /// record.
    async fn grant_parts(
        &self,
        _: SpaceId,
        _: FileId,
        _: Vec<(Token, u64)>,
        _: u64,
    ) -> Result<(), StoreError> {
        Ok(())
    }

    /// Behind API Gateway the file URLs are presigned S3 URLs: nothing to
    /// record.
    async fn grant_file(&self, _: Token, _: SpaceId, _: FileId, _: u64) -> Result<(), StoreError> {
        Ok(())
    }
}

/// The `files` item of a committed file.
fn file_item(space: SpaceId, id: FileId, file: &StoredFile) -> Item {
    Item::from([
        (attr::SPACE.to_owned(), b(&space.0)),
        (attr::ID.to_owned(), b(&id.0)),
        (attr::SIZE.to_owned(), crate::item::n(file.size)),
        (attr::UPLOADER.to_owned(), b(&file.uploader.0)),
        (
            attr::COMMITTED_AT.to_owned(),
            crate::item::n(file.committed_at),
        ),
    ])
}

/// A string attribute.
fn s(text: &str) -> AttributeValue {
    AttributeValue::S(text.to_owned())
}
