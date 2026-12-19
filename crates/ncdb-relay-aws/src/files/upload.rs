//! Beginning, taking over and reading an upload of a stored file: its item
//! in `uploads` and its S3 multipart upload.

use std::collections::BTreeMap;

use aws_sdk_s3::error::ProvideErrorMetadata;
use aws_sdk_s3::types::ChecksumAlgorithm;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ncdb_core::ids::SpaceId;
use ncdb_relay::FILE_UPLOAD_KEPT_FOR;
use ncdb_relay::store::file::{FileUpload, HeldPart};
use ncdb_relay::store::{FileId, StoreError};

use super::{Begun, begun, s, upload_item, upload_of};
use crate::item::{Item, b, failed, get_b, n, ttl};
use crate::schema::attr;
use crate::{Aws, file_key, file_upload_key};

/// Whether a conditional DynamoDB call failed on its condition.
macro_rules! condition_failed {
    ($error:expr) => {
        $error
            .as_service_error()
            .is_some_and(|e| e.is_conditional_check_failed_exception())
    };
}

/// The item of `upload` of `id` in `space`, filling `upload_id`.
fn item_of(space: SpaceId, id: FileId, upload: &FileUpload, upload_id: &str) -> Item {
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

/// A new S3 multipart upload for `id` in `space`, whose parts carry their
/// SHA-256 checksums.
async fn create(aws: &Aws, space: SpaceId, id: FileId) -> Result<String, StoreError> {
    let created = aws
        .s3
        .create_multipart_upload()
        .bucket(&aws.names.bucket)
        .key(file_key(space, id))
        .checksum_algorithm(ChecksumAlgorithm::Sha256)
        .send()
        .await
        .map_err(failed("begin a multipart upload"))?;
    created
        .upload_id
        .ok_or_else(|| StoreError("begin a multipart upload: no upload id".into()))
}

/// Aborts the multipart upload `upload_id` of `id` in `space`; one that is
/// gone already is fine.
pub(crate) async fn abort(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload_id: &str,
) -> Result<(), StoreError> {
    let aborted = aws
        .s3
        .abort_multipart_upload()
        .bucket(&aws.names.bucket)
        .key(file_key(space, id))
        .upload_id(upload_id)
        .send()
        .await;
    match aborted {
        Ok(_) => Ok(()),
        Err(error) if error.code() == Some("NoSuchUpload") => Ok(()),
        Err(error) => Err(failed("abort a multipart upload")(error)),
    }
}

/// Drops the uploads of stored files begun at or before `stale`, with
/// their multipart uploads.
async fn sweep(aws: &Aws, stale: u64) -> Result<(), StoreError> {
    let mut start = None;
    loop {
        let page = aws
            .db
            .scan()
            .table_name(&aws.names.uploads)
            .filter_expression("attribute_exists(#began) AND #began <= :stale")
            .expression_attribute_names("#began", attr::BEGAN_AT)
            .expression_attribute_values(":stale", n(stale))
            .set_exclusive_start_key(start)
            .send()
            .await
            .map_err(failed("sweep the file uploads"))?;
        for item in page.items() {
            let key = get_b(item, "uploads", attr::ID)?;
            let begun = upload_of(item)?;
            let (space, id) = key.split_at(16);
            let space = SpaceId(space.try_into().map_err(|_| bad_key())?);
            let id = FileId(id.try_into().map_err(|_| bad_key())?);
            abort(aws, space, id, &begun.upload_id).await?;
            aws.db
                .delete_item()
                .table_name(&aws.names.uploads)
                .key(attr::ID, b(&key))
                .condition_expression("#upload = :upload")
                .expression_attribute_names("#upload", attr::UPLOAD_ID)
                .expression_attribute_values(":upload", s(&begun.upload_id))
                .send()
                .await
                .map(|_| ())
                .or_else(|error| {
                    if condition_failed!(error) {
                        Ok(())
                    } else {
                        Err(failed("drop a stale file upload")(error))
                    }
                })?;
        }
        match page.last_evaluated_key {
            Some(key) => start = Some(key),
            None => return Ok(()),
        }
    }
}

fn bad_key() -> StoreError {
    StoreError("an item of uploads has no valid id".into())
}

/// Records `upload` of `id` in `space` unless one is recorded; the one
/// recorded afterwards.
pub(crate) async fn begin(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload: FileUpload,
    stale: u64,
) -> Result<FileUpload, StoreError> {
    sweep(aws, stale).await?;
    if let Some(item) = upload_item(aws, space, id).await? {
        return Ok(upload_of(&item)?.upload);
    }
    let upload_id = create(aws, space, id).await?;
    let put = aws
        .db
        .put_item()
        .table_name(&aws.names.uploads)
        .set_item(Some(item_of(space, id, &upload, &upload_id)))
        .condition_expression("attribute_not_exists(#id)")
        .expression_attribute_names("#id", attr::ID)
        .send()
        .await;
    match put {
        Ok(_) => Ok(upload),
        Err(error) if condition_failed!(error) => {
            abort(aws, space, id, &upload_id).await?;
            current(aws, space, id).await
        }
        Err(error) => Err(failed("record a file upload")(error)),
    }
}

/// The upload recorded now, which a lost race leaves.
async fn current(aws: &Aws, space: SpaceId, id: FileId) -> Result<FileUpload, StoreError> {
    begun(aws, space, id)
        .await?
        .map(|begun| begun.upload)
        .ok_or_else(|| StoreError("a file upload vanished while it was recorded".into()))
}

/// Replaces the recorded upload of `id` in `space` by `to`, with a new
/// multipart upload, while the recorded one is `from`; the one recorded
/// afterwards.
pub(crate) async fn take_over(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    from: FileUpload,
    to: FileUpload,
) -> Result<FileUpload, StoreError> {
    let Some(Begun { upload, upload_id }) = begun(aws, space, id).await? else {
        return Err(StoreError("no file upload to take over".into()));
    };
    if upload != from {
        return Ok(upload);
    }
    let new_id = create(aws, space, id).await?;
    let put = aws
        .db
        .put_item()
        .table_name(&aws.names.uploads)
        .set_item(Some(item_of(space, id, &to, &new_id)))
        .condition_expression("#upload = :upload")
        .expression_attribute_names("#upload", attr::UPLOAD_ID)
        .expression_attribute_values(":upload", s(&upload_id))
        .send()
        .await;
    match put {
        Ok(_) => {
            abort(aws, space, id, &upload_id).await?;
            Ok(to)
        }
        Err(error) if condition_failed!(error) => {
            abort(aws, space, id, &new_id).await?;
            current(aws, space, id).await
        }
        Err(error) => Err(failed("take over a file upload")(error)),
    }
}

/// The parts S3 holds of the multipart upload `upload_id` of `id` in
/// `space`, by number from 0, each with the SHA-256 checksum S3 computed
/// and checked, its size and when it arrived.
pub(crate) async fn held_parts(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload_id: &str,
) -> Result<BTreeMap<u64, HeldPart>, StoreError> {
    let mut held = BTreeMap::new();
    let mut marker = None;
    loop {
        let listed = aws
            .s3
            .list_parts()
            .bucket(&aws.names.bucket)
            .key(file_key(space, id))
            .upload_id(upload_id)
            .set_part_number_marker(marker)
            .send()
            .await;
        let listed = match listed {
            Ok(listed) => listed,
            Err(error) if error.code() == Some("NoSuchUpload") => {
                return Ok(BTreeMap::new());
            }
            Err(error) => return Err(failed("list a file's parts")(error)),
        };
        for part in listed.parts() {
            let (number, hash, size, at) = (
                part.part_number(),
                part.checksum_sha256(),
                part.size(),
                part.last_modified(),
            );
            let (Some(number), Some(hash), Some(size), Some(at)) = (number, hash, size, at) else {
                return Err(StoreError(
                    "list a file's parts: a part lacks a field".into(),
                ));
            };
            let hash: [u8; 32] = STANDARD
                .decode(hash)
                .ok()
                .and_then(|hash| hash.try_into().ok())
                .ok_or_else(|| StoreError("list a file's parts: no SHA-256 checksum".into()))?;
            let n = u64::try_from(number - 1)
                .map_err(|_| StoreError("list a file's parts: a part number below 1".into()))?;
            let at = u64::try_from(at.to_millis().unwrap_or(0)).unwrap_or(0);
            let size = u64::try_from(size).unwrap_or(0);
            held.insert(n, HeldPart { hash, size, at });
        }
        if listed.is_truncated() == Some(true) {
            marker = listed.next_part_number_marker;
        } else {
            return Ok(held);
        }
    }
}
