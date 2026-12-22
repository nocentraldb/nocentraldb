//! Beginning, taking over and reading an upload of a stored file: its item
//! in `uploads` and its S3 multipart upload.

use std::collections::BTreeMap;

use aws_sdk_s3::error::ProvideErrorMetadata;
use aws_sdk_s3::types::{ChecksumAlgorithm, Part};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::file::{FileUpload, HeldPart};
use ncdb_relay::store::{FileId, StoreError};

use super::begun;
use super::item::{self, Begun};
use crate::item::Item;
use crate::item::{b, failed};
use crate::schema::attr;
use crate::{Aws, file_key, file_upload_key};

/// How many parts one `ListParts` page holds. A sealed file has at most a
/// few hundred parts, so a large one takes more than one page.
const PARTS_PAGE: i32 = 100;

/// Whether a conditional DynamoDB call failed on its condition.
macro_rules! condition_failed {
    ($error:expr) => {
        $error
            .as_service_error()
            .is_some_and(|e| e.is_conditional_check_failed_exception())
    };
}

fn s(text: &str) -> aws_sdk_dynamodb::types::AttributeValue {
    aws_sdk_dynamodb::types::AttributeValue::S(text.to_owned())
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

/// Whether S3 holds the object of `id` in `space`.
pub(crate) async fn object_exists(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<bool, StoreError> {
    let head = aws
        .s3
        .head_object()
        .bucket(&aws.names.bucket)
        .key(file_key(space, id))
        .send()
        .await;
    match head {
        Ok(_) => Ok(true),
        Err(error) if error.as_service_error().is_some_and(|e| e.is_not_found()) => Ok(false),
        Err(error) => Err(failed("look for a stored file's object")(error)),
    }
}

/// The parts S3 holds of the multipart upload `upload_id`, page by page;
/// none when S3 no longer has the multipart upload.
pub(crate) async fn list_parts(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload_id: &str,
) -> Result<Option<Vec<Part>>, StoreError> {
    let mut parts = Vec::new();
    let mut marker = None;
    loop {
        let listed = aws
            .s3
            .list_parts()
            .bucket(&aws.names.bucket)
            .key(file_key(space, id))
            .upload_id(upload_id)
            .max_parts(PARTS_PAGE)
            .set_part_number_marker(marker)
            .send()
            .await;
        let listed = match listed {
            Ok(listed) => listed,
            Err(error) if error.code() == Some("NoSuchUpload") => return Ok(None),
            Err(error) => return Err(failed("list a file's parts")(error)),
        };
        parts.extend(listed.parts().iter().cloned());
        match (listed.is_truncated(), listed.next_part_number_marker) {
            (Some(true), Some(next)) => marker = Some(next),
            _ => return Ok(Some(parts)),
        }
    }
}

/// Drops the stale upload `stale` of `id` in `space`: its multipart upload,
/// as far as S3 lets it, and its item, if the item still names it.
async fn drop_stale(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    stale: &Begun,
) -> Result<(), StoreError> {
    // The bucket's lifecycle rule aborts what this leaves.
    let _ = abort(aws, space, id, &stale.upload_id).await;
    let deleted = aws
        .db
        .delete_item()
        .table_name(&aws.names.uploads)
        .key(attr::ID, b(&file_upload_key(space, id)))
        .condition_expression("#upload = :upload")
        .expression_attribute_names("#upload", attr::UPLOAD_ID)
        .expression_attribute_values(":upload", s(&stale.upload_id))
        .send()
        .await;
    match deleted {
        Ok(_) => Ok(()),
        Err(error) if condition_failed!(error) => Ok(()),
        Err(error) => Err(failed("drop a stale file upload")(error)),
    }
}

/// Records `upload` of `id` in `space` unless one is recorded that began
/// after `stale`; the one recorded afterwards.
/// Drops the `uploads` item `found` of `id` in `space` that no reader can
/// parse, with the multipart upload it names, if it names one, while the
/// item still names the same.
pub(crate) async fn drop_unreadable(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    found: &Item,
) -> Result<(), StoreError> {
    let named = found.get(attr::UPLOAD_ID);
    if let Some(upload_id) = named.and_then(|value| value.as_s().ok()) {
        // The bucket's lifecycle rule aborts what this leaves.
        let _ = abort(aws, space, id, upload_id).await;
    }
    let delete = aws
        .db
        .delete_item()
        .table_name(&aws.names.uploads)
        .key(attr::ID, b(&file_upload_key(space, id)))
        .expression_attribute_names("#upload", attr::UPLOAD_ID);
    let delete = match named {
        Some(value) => delete
            .condition_expression("#upload = :upload")
            .expression_attribute_values(":upload", value.clone()),
        None => delete.condition_expression("attribute_not_exists(#upload)"),
    };
    match delete.send().await {
        Ok(_) => Ok(()),
        Err(error) if condition_failed!(error) => Ok(()),
        Err(error) => Err(failed("drop an unreadable file upload")(error)),
    }
}

pub(crate) async fn begin(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload: FileUpload,
    stale: u64,
) -> Result<FileUpload, StoreError> {
    if let Some(found) = begun(aws, space, id).await? {
        if found.upload.began_at > stale {
            return Ok(found.upload);
        }
        drop_stale(aws, space, id, &found).await?;
    }
    let upload_id = create(aws, space, id).await?;
    let put = aws
        .db
        .put_item()
        .table_name(&aws.names.uploads)
        .set_item(Some(item::upload_item(space, id, &upload, &upload_id)))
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

/// Points the upload of `id` in `space` at `to`, a new multipart upload,
/// while its item still names `from`; whether it did. A refused change
/// aborts `to`.
async fn repoint(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload: &FileUpload,
    from: &str,
    to: &str,
) -> Result<bool, StoreError> {
    let put = aws
        .db
        .put_item()
        .table_name(&aws.names.uploads)
        .set_item(Some(item::upload_item(space, id, upload, to)))
        .condition_expression("#upload = :upload")
        .expression_attribute_names("#upload", attr::UPLOAD_ID)
        .expression_attribute_values(":upload", s(from))
        .send()
        .await;
    match put {
        Ok(_) => Ok(true),
        Err(error) if condition_failed!(error) => {
            abort(aws, space, id, to).await?;
            Ok(false)
        }
        Err(error) => Err(failed("point a file upload at a new multipart upload")(
            error,
        )),
    }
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
    if repoint(aws, space, id, &to, &upload_id, &new_id).await? {
        abort(aws, space, id, &upload_id).await?;
        Ok(to)
    } else {
        current(aws, space, id).await
    }
}

/// The parts S3 holds of the recorded upload of `id` in `space`, by number
/// from 0, each with the SHA-256 checksum S3 computed and checked, its size
/// and when it arrived. An upload whose multipart upload S3 no longer has,
/// while S3 holds no object of the file, starts a fresh multipart upload
/// and holds no part.
pub(crate) async fn held_parts(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
) -> Result<BTreeMap<u64, HeldPart>, StoreError> {
    let Some(Begun { upload, upload_id }) = begun(aws, space, id).await? else {
        return Ok(BTreeMap::new());
    };
    let Some(parts) = list_parts(aws, space, id, &upload_id).await? else {
        if !object_exists(aws, space, id).await? {
            let fresh = create(aws, space, id).await?;
            repoint(aws, space, id, &upload, &upload_id, &fresh).await?;
        }
        return Ok(BTreeMap::new());
    };
    let mut held = BTreeMap::new();
    for part in parts {
        let (Some(number), Some(hash), Some(size), Some(at)) = (
            part.part_number(),
            part.checksum_sha256(),
            part.size(),
            part.last_modified(),
        ) else {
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
    Ok(held)
}
