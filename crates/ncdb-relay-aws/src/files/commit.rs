//! Committing and copying a stored file, and finishing either when it was
//! interrupted. One transaction records the file, waiting for S3, and
//! raises the counts within the limit; then S3 completes the multipart
//! upload or copies the object, and the wait ends. A step S3 refuses
//! outright takes the record and the counts back.

use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::types::{
    AttributeValue, ConditionCheck, Delete, Put, TransactWriteItem, Update,
};
use aws_sdk_s3::error::ProvideErrorMetadata;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::file::{Charge, Recorded, StoredFile};
use ncdb_relay::store::{FileId, StoreError};

use super::item::{Begun, Pending, file_item};
use super::upload::{list_parts, object_exists};
use super::{begun, file_record, stored_file};
use crate::item::{self, ATTEMPTS, b, failed, n};
use crate::schema::attr;
use crate::{Aws, file_key, file_upload_key, usage_key};

/// The codes with which S3 refuses to complete a multipart upload for good:
/// the parts it holds can never make the object.
const REFUSED: [&str; 3] = ["InvalidPart", "InvalidPartOrder", "EntityTooSmall"];

fn s(text: &str) -> AttributeValue {
    AttributeValue::S(text.to_owned())
}

/// The transaction item that puts the `files` item of `id` in `space`,
/// waiting for `pending`, unless one is there.
fn put_file(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    file: &StoredFile,
    pending: &Pending,
) -> TransactWriteItem {
    let put = Put::builder()
        .table_name(&aws.names.files)
        .set_item(Some(file_item(space, id, file, Some(pending))))
        .condition_expression("attribute_not_exists(#space)")
        .expression_attribute_names("#space", attr::SPACE)
        .build()
        .expect("a put names its table and item");
    TransactWriteItem::builder().put(put).build()
}

/// The transaction item that adds `delta` to the `file_bytes` of the
/// `spaces` item under `key`, on the condition that it leaves `room` when
/// given.
fn add(aws: &Aws, key: Vec<u8>, delta: i128, room: Option<u64>) -> TransactWriteItem {
    let mut update = Update::builder()
        .table_name(&aws.names.spaces)
        .key(attr::SPACE, b(&key))
        .update_expression("ADD #bytes :delta")
        .expression_attribute_names("#bytes", attr::FILE_BYTES)
        .expression_attribute_values(":delta", AttributeValue::N(delta.to_string()));
    if let Some(room) = room {
        update = update
            .condition_expression("attribute_not_exists(#bytes) OR #bytes <= :room")
            .expression_attribute_values(":room", n(room));
    }
    let update = update
        .build()
        .expect("an update names its table, key and expression");
    TransactWriteItem::builder().update(update).build()
}

/// The room the identity's count must leave for `size` bytes under its
/// limit, if it has one; `Err` when `size` alone exceeds the limit.
fn room(charge: &Charge, size: u64) -> Result<Option<u64>, ()> {
    match charge.limit {
        None => Ok(None),
        Some(limit) => limit.checked_sub(size).map(Some).ok_or(()),
    }
}

/// How a transaction ended.
enum Ended {
    Done,
    /// A condition cancelled it, with each item's reason code.
    Refused(Vec<String>),
}

/// Runs `items` as one transaction, retrying while other transactions get
/// in the way.
async fn transact(
    aws: &Aws,
    items: Vec<TransactWriteItem>,
    step: &'static str,
) -> Result<Ended, StoreError> {
    for attempt in 1..=ATTEMPTS {
        let result = aws
            .db
            .transact_write_items()
            .set_transact_items(Some(items.clone()))
            .send()
            .await;
        let error = match result {
            Ok(_) => return Ok(Ended::Done),
            Err(error) => error,
        };
        match error.as_service_error() {
            Some(TransactWriteItemsError::TransactionCanceledException(cancelled)) => {
                let codes: Vec<String> = cancelled
                    .cancellation_reasons()
                    .iter()
                    .map(|reason| reason.code().unwrap_or("None").to_owned())
                    .collect();
                if codes.iter().any(|code| code == "ConditionalCheckFailed") {
                    return Ok(Ended::Refused(codes));
                }
                item::back_off(attempt).await;
            }
            Some(TransactWriteItemsError::TransactionInProgressException(_))
            | Some(TransactWriteItemsError::ProvisionedThroughputExceededException(_))
            | Some(TransactWriteItemsError::ThrottlingException(_)) => {
                item::back_off(attempt).await;
            }
            _ => return Err(failed(step)(error)),
        }
    }
    Err(StoreError(format!(
        "{step}: too many conflicting transactions"
    )))
}

fn refused_at(codes: &[String], index: usize) -> bool {
    codes
        .get(index)
        .is_some_and(|code| code == "ConditionalCheckFailed")
}

/// What S3 did with a step.
enum Step {
    /// S3 holds the file's object.
    Done,
    /// S3 refused it for good.
    Refused,
}

/// Completes the multipart upload `upload_id` of `id` in `space` from the
/// parts S3 lists. A lost answer, or an upload completed before, shows as
/// the object S3 holds.
async fn complete(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    upload_id: &str,
) -> Result<Step, StoreError> {
    let Some(parts) = list_parts(aws, space, id, upload_id).await? else {
        return Ok(if object_exists(aws, space, id).await? {
            Step::Done
        } else {
            Step::Refused
        });
    };
    let parts = parts
        .iter()
        .map(|part| {
            CompletedPart::builder()
                .set_part_number(part.part_number())
                .set_e_tag(part.e_tag().map(str::to_owned))
                .set_checksum_sha256(part.checksum_sha256().map(str::to_owned))
                .build()
        })
        .collect();
    let completed = aws
        .s3
        .complete_multipart_upload()
        .bucket(&aws.names.bucket)
        .key(file_key(space, id))
        .upload_id(upload_id)
        .multipart_upload(
            CompletedMultipartUpload::builder()
                .set_parts(Some(parts))
                .build(),
        )
        .send()
        .await;
    match completed {
        Ok(_) => Ok(Step::Done),
        Err(error) if error.code().is_some_and(|code| REFUSED.contains(&code)) => Ok(Step::Refused),
        Err(error) => match object_exists(aws, space, id).await? {
            true => Ok(Step::Done),
            false => Err(failed("complete a stored file's multipart upload")(error)),
        },
    }
}

/// Copies the object of `id` from `from` into `to`. A source S3 no longer
/// has refuses it; a lost answer shows as the copy S3 holds.
async fn copy_object(
    aws: &Aws,
    from: SpaceId,
    to: SpaceId,
    id: FileId,
) -> Result<Step, StoreError> {
    let copied = aws
        .s3
        .copy_object()
        .bucket(&aws.names.bucket)
        .key(file_key(to, id))
        .copy_source(format!("{}/{}", aws.names.bucket, file_key(from, id)))
        .send()
        .await;
    match copied {
        Ok(_) => Ok(Step::Done),
        Err(error) if error.code() == Some("NoSuchKey") => Ok(Step::Refused),
        Err(error) => match object_exists(aws, to, id).await? {
            true => Ok(Step::Done),
            false => Err(failed("copy a stored file's object")(error)),
        },
    }
}

/// A condition expression with its names and values.
struct Waiting {
    condition: &'static str,
    names: [(&'static str, &'static str); 2],
    values: [(&'static str, AttributeValue); 2],
}

/// The condition that the `files` item of a file still waits for
/// `pending` from the attempt that committed `file`, with its names and
/// values. The time of the commit tells two attempts at the same step
/// apart, so that one never ends or takes back the other's record.
fn waiting_for(file: &StoredFile, pending: &Pending) -> Waiting {
    let (attribute, value) = match pending {
        Pending::Complete { upload_id, .. } => (attr::UPLOAD_ID, s(upload_id)),
        Pending::Copy { from, .. } => (attr::COPY_FROM, b(&from.0)),
    };
    Waiting {
        condition: "#wait = :wait AND #at = :at",
        names: [("#wait", attribute), ("#at", attr::COMMITTED_AT)],
        values: [(":wait", value), (":at", n(file.committed_at))],
    }
}

/// Finishes the step the committed file `id` of `space` waits for: the
/// file as committed once S3 did it; none once S3 refused it and the
/// record and the counts are taken back; an error while S3 can still do
/// it, which leaves the wait for the next read.
pub(crate) async fn finish(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    file: &StoredFile,
    pending: &Pending,
) -> Result<Option<StoredFile>, StoreError> {
    let step = match pending {
        Pending::Complete { upload_id, .. } => complete(aws, space, id, upload_id).await?,
        Pending::Copy { from, .. } => copy_object(aws, *from, space, id).await?,
    };
    match step {
        Step::Done => {
            end_wait(aws, space, id, file, pending).await?;
            Ok(Some(*file))
        }
        Step::Refused => {
            take_back(aws, space, id, file, pending).await?;
            Ok(None)
        }
    }
}

/// Ends the wait of the `files` item of `id` in `space` for `pending`
/// from the attempt that committed `file`, and a completed upload's item,
/// each while it still names that step. An error when the record is gone
/// or waits for another attempt: the step S3 did is not this record's.
async fn end_wait(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    file: &StoredFile,
    pending: &Pending,
) -> Result<(), StoreError> {
    let Waiting {
        condition,
        names,
        values,
    } = waiting_for(file, pending);
    let mut update = aws
        .db
        .update_item()
        .table_name(&aws.names.files)
        .key(attr::SPACE, b(&space.0))
        .key(attr::ID, b(&id.0))
        .update_expression("REMOVE #wait, #identity")
        .condition_expression(condition)
        .expression_attribute_names("#identity", attr::IDENTITY);
    for (name, attribute) in names {
        update = update.expression_attribute_names(name, attribute);
    }
    for (key, value) in values {
        update = update.expression_attribute_values(key, value);
    }
    match update.send().await {
        Ok(_) => {}
        Err(error)
            if error
                .as_service_error()
                .is_some_and(|e| e.is_conditional_check_failed_exception()) =>
        {
            // Another call may have ended this wait first.
            match file_record(aws, space, id).await? {
                Some((found, None)) if found == *file => {}
                _ => {
                    return Err(StoreError(
                        "end a stored file's wait: its record is gone or another's".into(),
                    ));
                }
            }
        }
        Err(error) => return Err(failed("end a stored file's wait")(error)),
    }
    if let Pending::Complete { upload_id, .. } = pending {
        let deleted = aws
            .db
            .delete_item()
            .table_name(&aws.names.uploads)
            .key(attr::ID, b(&file_upload_key(space, id)))
            .condition_expression("#upload = :upload")
            .expression_attribute_names("#upload", attr::UPLOAD_ID)
            .expression_attribute_values(":upload", s(upload_id))
            .send()
            .await;
        if let Err(error) = deleted
            && !error
                .as_service_error()
                .is_some_and(|e| e.is_conditional_check_failed_exception())
        {
            return Err(failed("end a committed file's upload")(error));
        }
    }
    Ok(())
}

/// Takes back a record S3 refused to follow: deletes the `files` item of
/// `id` in `space` while it still waits for `pending` from the attempt
/// that committed `file`, and lowers the space's and the identity's counts
/// by its size with it. The upload stays.
async fn take_back(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    file: &StoredFile,
    pending: &Pending,
) -> Result<(), StoreError> {
    let Waiting {
        condition,
        names,
        values,
    } = waiting_for(file, pending);
    let identity = match pending {
        Pending::Complete { identity, .. } | Pending::Copy { identity, .. } => *identity,
    };
    let mut unrecord = Delete::builder()
        .table_name(&aws.names.files)
        .key(attr::SPACE, b(&space.0))
        .key(attr::ID, b(&id.0))
        .condition_expression(condition);
    for (name, attribute) in names {
        unrecord = unrecord.expression_attribute_names(name, attribute);
    }
    for (key, value) in values {
        unrecord = unrecord.expression_attribute_values(key, value);
    }
    let unrecord = unrecord.build().expect("a delete names its table and key");
    let size = -i128::from(file.size);
    let items = vec![
        TransactWriteItem::builder().delete(unrecord).build(),
        add(aws, space.0.to_vec(), size, None),
        add(aws, usage_key(identity), size, None),
    ];
    // A refused condition: another call finished or took back the step.
    transact(aws, items, "take back a stored file")
        .await
        .map(|_| ())
}

/// What a commit or copy that found another's record of `id` in `space`
/// answers: held once that record's step is done; an error while it may
/// still be refused, or once it was.
async fn held(aws: &Aws, space: SpaceId, id: FileId) -> Result<Recorded, StoreError> {
    match stored_file(aws, space, id).await? {
        Some(_) => Ok(Recorded::Held),
        None => Err(StoreError(
            "record a stored file: another attempt's record was taken back".into(),
        )),
    }
}

/// Records the upload of `id` as `file` of `space`, waiting for S3, raises
/// both counts, and then has S3 complete it.
pub(crate) async fn commit(
    aws: &Aws,
    space: SpaceId,
    id: FileId,
    file: StoredFile,
    charge: Charge,
) -> Result<Recorded, StoreError> {
    if stored_file(aws, space, id).await?.is_some() {
        return Ok(Recorded::Held);
    }
    let Some(Begun { upload_id, .. }) = begun(aws, space, id).await? else {
        return Err(StoreError("no file upload to commit".into()));
    };
    let Ok(room) = room(&charge, file.size) else {
        return Ok(Recorded::OverLimit);
    };
    let pending = Pending::Complete {
        upload_id: upload_id.clone(),
        identity: charge.identity,
    };
    let upload_stays = ConditionCheck::builder()
        .table_name(&aws.names.uploads)
        .key(attr::ID, b(&file_upload_key(space, id)))
        .condition_expression("#upload = :upload")
        .expression_attribute_names("#upload", attr::UPLOAD_ID)
        .expression_attribute_values(":upload", s(&upload_id))
        .build()
        .expect("a condition check names its table, key and condition");
    let size = i128::from(file.size);
    let items = vec![
        put_file(aws, space, id, &file, &pending),
        TransactWriteItem::builder()
            .condition_check(upload_stays)
            .build(),
        add(aws, space.0.to_vec(), size, None),
        add(aws, usage_key(charge.identity), size, room),
    ];
    match transact(aws, items, "commit a stored file").await? {
        Ended::Done => {}
        Ended::Refused(codes) if refused_at(&codes, 0) => return held(aws, space, id).await,
        Ended::Refused(codes) if refused_at(&codes, 3) => return Ok(Recorded::OverLimit),
        Ended::Refused(_) => {
            return Err(StoreError(
                "commit a stored file: its upload changed".into(),
            ));
        }
    }
    match finish(aws, space, id, &file, &pending).await? {
        Some(_) => Ok(Recorded::Recorded),
        None => Err(StoreError(
            "commit a stored file: S3 refused to complete it".into(),
        )),
    }
}

/// Records the committed file `id` of `from` as `file` of `to`, waiting
/// for S3, counts it for `to`, and then has S3 copy its object.
pub(crate) async fn copy(
    aws: &Aws,
    from: SpaceId,
    to: SpaceId,
    id: FileId,
    file: StoredFile,
    charge: Charge,
) -> Result<Recorded, StoreError> {
    if stored_file(aws, to, id).await?.is_some() {
        return Ok(Recorded::Held);
    }
    let Ok(room) = room(&charge, file.size) else {
        return Ok(Recorded::OverLimit);
    };
    let pending = Pending::Copy {
        from,
        identity: charge.identity,
    };
    let size = i128::from(file.size);
    let items = vec![
        put_file(aws, to, id, &file, &pending),
        add(aws, to.0.to_vec(), size, None),
        add(aws, usage_key(charge.identity), size, room),
    ];
    match transact(aws, items, "copy a stored file").await? {
        Ended::Done => {}
        Ended::Refused(codes) if refused_at(&codes, 0) => return held(aws, to, id).await,
        Ended::Refused(_) => return Ok(Recorded::OverLimit),
    }
    match finish(aws, to, id, &file, &pending).await? {
        Some(_) => Ok(Recorded::Recorded),
        None => Err(StoreError(
            "copy a stored file: S3 has no object to copy".into(),
        )),
    }
}
