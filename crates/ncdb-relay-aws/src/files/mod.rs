//! The spaces' file stores on AWS (RFC 0007, "Stored files", "How stored
//! files go to S3"; NOC-852). The relay core runs every check; this module
//! only stores. The items are laid out in [`item`].
//!
//! - **An upload** is an item in `uploads` that names the S3 multipart
//!   upload it fills under [`file_key`](crate::file_key). The parts go
//!   straight into that multipart upload through presigned `UploadPart`
//!   URLs, each under the SHA-256 checksum the member announced; the store
//!   reads them back with `ListParts`.
//! - **A committed file** is an item in `files`. The space's item in
//!   `spaces` counts the space's stored bytes, and the identity's item
//!   under [`usage_key`] the stored bytes of the spaces it created; both
//!   name the count `file_bytes`, as the admission item names the
//!   identity's limit, so which of the three it is follows from the item.
//!
//! Choices inside the core (NOC-852):
//!
//! - A commit first records the file, waiting for S3's completion, and
//!   raises both counts, in one `TransactWriteItems` within the identity's
//!   limit; the upload stays. Then S3 completes the multipart upload, and a
//!   second transaction ends the upload and the wait. A read of a file that
//!   still waits, after an interrupted commit, finishes it: S3 completes
//!   the upload, or holds the object already when its answer got lost. A
//!   completion that S3 refuses outright (`InvalidPart`, `InvalidPartOrder`,
//!   `EntityTooSmall`) takes the record and the counts back, so the commit
//!   changes nothing; any other failure leaves the wait for the next read.
//!   A copy is the same, with S3's `CopyObject` in place of the completion.
//!   The wait names its step and the time of the commit, so a late call of
//!   one attempt never ends or takes back another's record; a commit or
//!   copy that finds another's record answers once that record is
//!   finished.
//! - A takeover begins a new multipart upload, replaces the item on the
//!   condition that it still names the upload taken over, and then aborts
//!   the old one. An upload whose multipart upload S3 no longer has, and
//!   whose file S3 does not hold, starts a fresh multipart upload.
//! - Beginning an upload drops only a stale upload of the same file, with
//!   its multipart upload; an item no reader can parse counts as stale; `ttl` deletes the other stale items, and the
//!   bucket's lifecycle rule aborts their multipart uploads.

mod commit;
mod item;
mod upload;

use std::collections::BTreeMap;
use std::future::Future;

use ncdb_core::ids::SpaceId;
use ncdb_relay::store::file::{Charge, FileStore, FileUpload, HeldPart, Recorded, StoredFile};
use ncdb_relay::store::{FileId, StoreError, Token};

use crate::item::{Item, b, failed, get_n};
use crate::schema::attr;
use crate::{Aws, AwsStore, file_upload_key, usage_key};
use item::{Begun, file_of, upload_of};

/// The `uploads` item of `id` in `space`, read consistently.
async fn upload_item(aws: &Aws, space: SpaceId, id: FileId) -> Result<Option<Item>, StoreError> {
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

/// The recorded upload of `id` in `space`, with its multipart upload. An
/// item it cannot read counts as stale: it is dropped, and there is none.
pub(crate) async fn begun(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<Option<Begun>, StoreError> {
    let Some(found) = upload_item(aws, space, id).await? else {
        return Ok(None);
    };
    match upload_of(&found) {
        Ok(begun) => Ok(Some(begun)),
        Err(_) => {
            upload::drop_unreadable(aws, space, id, &found).await?;
            Ok(None)
        }
    }
}

/// The `files` item of `id` in `space`, read consistently: the file and
/// the step it still waits for.
pub(crate) async fn file_record(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<Option<(StoredFile, Option<item::Pending>)>, StoreError> {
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
    got.item.map(|item| file_of(&item)).transpose()
}

/// The committed file `id` of `space`, read consistently; a step it still
/// waits for is finished first, and a file whose step S3 refused is gone.
pub(crate) async fn stored_file(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<Option<StoredFile>, StoreError> {
    match file_record(aws, space, id).await? {
        None => Ok(None),
        Some((file, None)) => Ok(Some(file)),
        Some((file, Some(pending))) => commit::finish(aws, space, id, &file, &pending).await,
    }
}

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
        self.run(move |aws| async move { Ok(begun(&aws, space, id).await?.map(|b| b.upload_id)) })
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
        self.run(move |aws| async move { Ok(begun(&aws, space, id).await?.map(|b| b.upload)) })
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
        self.run(move |aws| async move { upload::held_parts(&aws, space, id).await })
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
