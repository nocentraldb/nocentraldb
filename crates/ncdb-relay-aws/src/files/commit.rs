//! Committing and copying a stored file: one transaction records it and
//! raises the counts within the limit.

use aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError;
use aws_sdk_dynamodb::types::{Delete, Put, TransactWriteItem, Update};
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::file::{Charge, Recorded, StoredFile};
use ncdb_relay::store::{FileId, StoreError};

use super::{Begun, file_item, s, stored_file, upload_item};
use crate::item::{self, ATTEMPTS, b, failed, n};
use crate::schema::attr;
use crate::{Aws, file_upload_key, usage_key};

/// The transaction item that puts the `files` item of `id` in `space`,
/// unless one is there.
fn put_file(aws: &Aws, space: SpaceId, id: FileId, file: &StoredFile) -> TransactWriteItem {
    let put = Put::builder()
        .table_name(&aws.names.files)
        .set_item(Some(file_item(space, id, file)))
        .condition_expression("attribute_not_exists(#space)")
        .expression_attribute_names("#space", attr::SPACE)
        .build()
        .expect("a put names its table and item");
    TransactWriteItem::builder().put(put).build()
}

/// The transaction item that adds `delta` to the `file_bytes` of the
/// `spaces` item under `key`, on `condition` with `room` when given.
fn add(aws: &Aws, key: Vec<u8>, delta: i128, room: Option<u64>) -> TransactWriteItem {
    let mut update = Update::builder()
        .table_name(&aws.names.spaces)
        .key(attr::SPACE, b(&key))
        .update_expression("ADD #bytes :delta")
        .expression_attribute_names("#bytes", attr::FILE_BYTES)
        .expression_attribute_values(
            ":delta",
            aws_sdk_dynamodb::types::AttributeValue::N(delta.to_string()),
        );
    if let Some(room) = room {
        update = update
            .condition_expression("attribute_not_exists(#bytes) OR #bytes <= :room")
            .expression_attribute_values(":room", n(room));
    }
    TransactWriteItem::builder()
        .update(
            update
                .build()
                .expect("an update names its table, key and expression"),
        )
        .build()
}

/// The room the identity's count must leave for `size` bytes under its
/// limit, if it has one: none means no condition. `Err` when `size` alone
/// exceeds the limit.
fn room(charge: &Charge, size: u64) -> Result<Option<u64>, ()> {
    match charge.limit {
        None => Ok(None),
        Some(limit) => limit.checked_sub(size).map(Some).ok_or(()),
    }
}

/// How a transaction ended.
enum Ended {
    Done,
    /// It was cancelled, with each item's reason code.
    Cancelled(Vec<String>),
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
                    return Ok(Ended::Cancelled(codes));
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

fn failed_on(codes: &[String], index: usize) -> bool {
    codes
        .get(index)
        .is_some_and(|code| code == "ConditionalCheckFailed")
}

/// Records the upload of `id` as `file` of `space`, ends the upload and
/// counts it, then completes its multipart upload.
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
    let Some(item) = upload_item(aws, space, id).await? else {
        return Err(StoreError("no file upload to commit".into()));
    };
    let Begun { upload_id, .. } = super::upload_of(&item)?;
    let Ok(room) = room(&charge, file.size) else {
        return Ok(Recorded::OverLimit);
    };
    let size = i128::from(file.size);
    let end_upload = Delete::builder()
        .table_name(&aws.names.uploads)
        .key(attr::ID, b(&file_upload_key(space, id)))
        .condition_expression("#upload = :upload")
        .expression_attribute_names("#upload", attr::UPLOAD_ID)
        .expression_attribute_values(":upload", s(&upload_id))
        .build()
        .expect("a delete names its table and key");
    let items = vec![
        put_file(aws, space, id, &file),
        TransactWriteItem::builder().delete(end_upload).build(),
        add(aws, space.0.to_vec(), size, None),
        add(aws, usage_key(charge.identity), size, room),
    ];
    match transact(aws, items, "commit a stored file").await? {
        Ended::Done => {}
        Ended::Cancelled(codes) if failed_on(&codes, 0) => return Ok(Recorded::Held),
        Ended::Cancelled(codes) if failed_on(&codes, 3) => return Ok(Recorded::OverLimit),
        Ended::Cancelled(_) => {
            return Err(StoreError(
                "commit a stored file: its upload changed".into(),
            ));
        }
    }
    Ok(Recorded::Recorded)
}

/// Copies the committed file `id` of `from` into `to` as `file`, counted
/// for `to`.
pub(crate) async fn copy(
    aws: &Aws,
    _from: SpaceId,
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
    let size = i128::from(file.size);
    let items = vec![
        put_file(aws, to, id, &file),
        add(aws, to.0.to_vec(), size, None),
        add(aws, usage_key(charge.identity), size, room),
    ];
    match transact(aws, items, "copy a stored file").await? {
        Ended::Done => {}
        Ended::Cancelled(codes) if failed_on(&codes, 0) => return Ok(Recorded::Held),
        Ended::Cancelled(_) => return Ok(Recorded::OverLimit),
    }
    Ok(Recorded::Recorded)
}
