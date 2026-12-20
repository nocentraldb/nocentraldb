//! The backend's tables and bucket, as RFC 0007 lays them out ("Tables and
//! keys", "How large changes go to S3"): every table on demand, binary ids
//! and numeric positions, the index of `members` on member id, the
//! control-only index of `log` (NOC-660), marked as needing no backfill, a TTL on
//! uploads and on the pairing mailbox (RFC 0019, "In the backend"), and
//! the lifecycle rule that deletes uploads after a
//! day. [`create`] makes them, for the tests and for a relay on one
//! machine; a deployment makes the same with its own tooling. [`delete`]
//! removes them with everything in them.

use std::time::Duration;

use aws_sdk_dynamodb::types::{
    AttributeDefinition, BillingMode, GlobalSecondaryIndex, KeySchemaElement, KeyType, Projection,
    ProjectionType, ScalarAttributeType, TableStatus, TimeToLiveSpecification,
};
use aws_sdk_s3::types::{
    BucketLifecycleConfiguration, BucketLocationConstraint, CreateBucketConfiguration,
    ExpirationStatus, LifecycleExpiration, LifecycleRule, LifecycleRuleFilter,
};
use ncdb_relay::store::StoreError;

use crate::Names;
use crate::controls;
use crate::item::failed;

/// The names of the attributes the backend writes and reads, in every
/// table (RFC 0007, "Tables and keys"; RFC 0019, "In the backend"). They
/// are part of the stored format: a rename here changes what an existing
/// table holds, so every name lives here, in a file that changes only with
/// the format (NOC-835).
pub(crate) mod attr {
    pub(crate) const ACCEPTED_AT: &str = "accepted_at";
    pub(crate) const ADMISSION_KEY: &str = "admission_key";
    pub(crate) const ANSWER: &str = "answer";
    pub(crate) const AT_NUMBER: &str = "at_number";
    pub(crate) const AT_POSITION: &str = "at_position";
    pub(crate) const AT_SPACE: &str = "at_space";
    pub(crate) const AUTHOR: &str = "author";
    /// When a stored file's upload began (NOC-852).
    pub(crate) const BEGAN_AT: &str = "began_at";
    pub(crate) const CHANGE: &str = "change";
    /// The member that challenged a pairing request (RFC 0019, "The
    /// challenge").
    pub(crate) const CHALLENGER: &str = "challenger";
    /// When the relay committed a stored file (NOC-852).
    pub(crate) const COMMITTED_AT: &str = "committed_at";
    /// The space a stored file is copied from, on its `files` item until
    /// S3 holds the copy (NOC-852).
    pub(crate) const COPY_FROM: &str = "copy_from";
    /// The dense number of a control item, 1, 2, 3 … per space (NOC-833
    /// Q1). A `keys` read tells from the numbers it gets whether the index
    /// lags behind the log.
    pub(crate) const CONTROL_NUMBER: &str = "control_number";
    /// The position of a control item, which only a control item carries:
    /// the sort key of [`super::index::CONTROLS`].
    pub(crate) const CONTROL_POSITION: &str = "control_position";
    /// The count of a space's control changes on its head item, so that a
    /// read knows how many the log holds (NOC-833 Q1).
    pub(crate) const CONTROLS: &str = "controls";
    pub(crate) const CREATED: &str = "created";
    /// An admission's limit of stored file bytes, from version 2 (RFC 0015,
    /// "Stored file bytes"); absent when it sets none.
    pub(crate) const FILE_BYTES: &str = "file_bytes";
    pub(crate) const CURRENT: &str = "current";
    pub(crate) const DONE: &str = "done";
    pub(crate) const EPOCH: &str = "epoch";
    pub(crate) const EXPIRES_AT: &str = "expires_at";
    pub(crate) const FRAME: &str = "frame";
    pub(crate) const FRAME_KEY: &str = "frame_key";
    pub(crate) const GENERATION: &str = "generation";
    pub(crate) const GUEST_SPACE: &str = "guest_space";
    /// A stored file's parts' SHA-256 hashes, in order (NOC-852).
    pub(crate) const HASHES: &str = "hashes";
    pub(crate) const HEAD: &str = "head";
    pub(crate) const ID: &str = "id";
    pub(crate) const IDENTITY: &str = "identity";
    pub(crate) const ITEM: &str = "item";
    pub(crate) const KIND: &str = "kind";
    pub(crate) const LAST_PASS_AT: &str = "last_pass_at";
    pub(crate) const MEMBER: &str = "member";
    pub(crate) const NUMBER: &str = "number";
    pub(crate) const OPEN: &str = "open";
    pub(crate) const OWNER: &str = "owner";
    pub(crate) const POSITION: &str = "position";
    /// The two positions of a pairing request's challenge, a list of two
    /// numbers.
    pub(crate) const POSITIONS: &str = "positions";
    pub(crate) const POSTED_AT: &str = "posted_at";
    pub(crate) const RECORD: &str = "record";
    pub(crate) const SEALED: &str = "sealed";
    pub(crate) const SIGNATURE: &str = "signature";
    pub(crate) const SIZE: &str = "size";
    pub(crate) const SPACE: &str = "space";
    pub(crate) const SPACES: &str = "spaces";
    pub(crate) const START_AFTER: &str = "start_after";
    pub(crate) const START_SPACE: &str = "start_space";
    pub(crate) const STATE: &str = "state";
    pub(crate) const STATEMENT: &str = "statement";
    pub(crate) const TTL: &str = "ttl";
    pub(crate) const UNTIL: &str = "until";
    /// The S3 multipart upload of a stored file's upload, and on its
    /// `files` item until S3 completed it (NOC-852).
    pub(crate) const UPLOAD_ID: &str = "upload_id";
    /// The member that uploaded a stored file (NOC-852).
    pub(crate) const UPLOADER: &str = "uploader";
    pub(crate) const VERSION: &str = "version";
    pub(crate) const WAIT: &str = "wait";
    pub(crate) const WRAPPED: &str = "wrapped";
    pub(crate) const WRITER: &str = "writer";
}

/// The names of the global secondary indexes, part of the stored format
/// as much as the attributes are.
pub(crate) mod index {
    /// The index of `members` on member id.
    pub(crate) const BY_MEMBER: &str = "by_member";
    /// The control-only index of `log` (NOC-660).
    pub const CONTROLS: &str = "controls";
}

/// A key attribute: its name, whether it is binary or a number, and
/// whether it is the partition or the sort key.
type Key = (&'static str, ScalarAttributeType, KeyType);

fn binary(name: &'static str, key: KeyType) -> Key {
    (name, ScalarAttributeType::B, key)
}

/// The key of each table, by its name in `names`.
fn tables(names: &Names) -> Vec<(&str, Vec<Key>)> {
    use KeyType::{Hash, Range};
    vec![
        (
            &names.log,
            vec![
                binary(attr::SPACE, Hash),
                (attr::POSITION, ScalarAttributeType::N, Range),
            ],
        ),
        (
            &names.changes,
            vec![binary(attr::SPACE, Hash), binary(attr::CHANGE, Range)],
        ),
        (&names.spaces, vec![binary(attr::SPACE, Hash)]),
        (
            &names.members,
            vec![binary(attr::SPACE, Hash), binary(attr::MEMBER, Range)],
        ),
        (
            &names.person_keys,
            vec![binary(attr::SPACE, Hash), binary(attr::ID, Range)],
        ),
        (&names.uploads, vec![binary(attr::ID, Hash)]),
        (
            &names.pairing,
            vec![binary(attr::IDENTITY, Hash), binary(attr::ITEM, Range)],
        ),
        (
            &names.files,
            vec![binary(attr::SPACE, Hash), binary(attr::ID, Range)],
        ),
    ]
}

fn built(e: impl std::fmt::Display) -> StoreError {
    StoreError(format!("the schema: {e}"))
}

/// Creates the tables and the bucket, and waits until every table is
/// active.
pub async fn create(
    db: &aws_sdk_dynamodb::Client,
    s3: &aws_sdk_s3::Client,
    names: &Names,
) -> Result<(), StoreError> {
    for (table, keys) in tables(names) {
        let mut create = db
            .create_table()
            .table_name(table)
            .billing_mode(BillingMode::PayPerRequest);
        for (name, kind, key) in &keys {
            create = create
                .attribute_definitions(
                    AttributeDefinition::builder()
                        .attribute_name(*name)
                        .attribute_type(kind.clone())
                        .build()
                        .map_err(built)?,
                )
                .key_schema(
                    KeySchemaElement::builder()
                        .attribute_name(*name)
                        .key_type(key.clone())
                        .build()
                        .map_err(built)?,
                );
        }
        if table == names.members {
            create = create.global_secondary_indexes(by_member()?);
        }
        if table == names.log {
            create = create
                .attribute_definitions(
                    AttributeDefinition::builder()
                        .attribute_name(attr::CONTROL_POSITION)
                        .attribute_type(ScalarAttributeType::N)
                        .build()
                        .map_err(built)?,
                )
                .global_secondary_indexes(controls_index()?);
        }
        create.send().await.map_err(failed("create a table"))?;
    }
    for table in tables(names).into_iter().map(|(table, _)| table) {
        active(db, table).await?;
    }
    // The log is new and empty: nothing is left to backfill.
    controls::mark_done(db, &names.spaces).await?;
    for table in [&names.uploads, &names.pairing] {
        db.update_time_to_live()
            .table_name(table)
            .time_to_live_specification(
                TimeToLiveSpecification::builder()
                    .attribute_name(attr::TTL)
                    .enabled(true)
                    .build()
                    .map_err(built)?,
            )
            .send()
            .await
            .map_err(failed("turn on a TTL"))?;
    }
    bucket(s3, &names.bucket).await
}

/// The index of `members` on member id, sorted by space id, with whether
/// the member is current.
fn by_member() -> Result<GlobalSecondaryIndex, StoreError> {
    GlobalSecondaryIndex::builder()
        .index_name(index::BY_MEMBER)
        .key_schema(
            KeySchemaElement::builder()
                .attribute_name(attr::MEMBER)
                .key_type(KeyType::Hash)
                .build()
                .map_err(built)?,
        )
        .key_schema(
            KeySchemaElement::builder()
                .attribute_name(attr::SPACE)
                .key_type(KeyType::Range)
                .build()
                .map_err(built)?,
        )
        .projection(
            Projection::builder()
                .projection_type(ProjectionType::Include)
                .non_key_attributes(attr::CURRENT)
                .build(),
        )
        .build()
        .map_err(built)
}

/// The control-only index of `log` (NOC-660): on space id, sorted by
/// `control_position`, which only a control item carries, with every
/// attribute, so that `keys` reads the frames from the index itself.
fn controls_index() -> Result<GlobalSecondaryIndex, StoreError> {
    GlobalSecondaryIndex::builder()
        .index_name(index::CONTROLS)
        .key_schema(
            KeySchemaElement::builder()
                .attribute_name(attr::SPACE)
                .key_type(KeyType::Hash)
                .build()
                .map_err(built)?,
        )
        .key_schema(
            KeySchemaElement::builder()
                .attribute_name(attr::CONTROL_POSITION)
                .key_type(KeyType::Range)
                .build()
                .map_err(built)?,
        )
        .projection(
            Projection::builder()
                .projection_type(ProjectionType::All)
                .build(),
        )
        .build()
        .map_err(built)
}

/// Waits until a table and its indexes are active, for at most a minute.
async fn active(db: &aws_sdk_dynamodb::Client, table: &str) -> Result<(), StoreError> {
    for _ in 0..120 {
        let out = db
            .describe_table()
            .table_name(table)
            .send()
            .await
            .map_err(failed("describe a table"))?;
        let Some(description) = out.table else {
            continue;
        };
        let indexes_active = description
            .global_secondary_indexes()
            .iter()
            .all(|index| index.index_status().is_none_or(|s| s.as_str() == "ACTIVE"));
        if description.table_status == Some(TableStatus::Active) && indexes_active {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(StoreError("a table did not become active".into()))
}

/// Creates the bucket, in the S3 client's region, with the rule that
/// deletes uploads a day old.
async fn bucket(s3: &aws_sdk_s3::Client, bucket: &str) -> Result<(), StoreError> {
    let mut create = s3.create_bucket().bucket(bucket);
    let region = s3.config().region().map(|r| r.as_ref().to_owned());
    if let Some(region) = region.filter(|r| r != "us-east-1") {
        create = create.create_bucket_configuration(
            CreateBucketConfiguration::builder()
                .location_constraint(BucketLocationConstraint::from(region.as_str()))
                .build(),
        );
    }
    create.send().await.map_err(failed("create the bucket"))?;
    let rule = LifecycleRule::builder()
        .id("uploads-after-a-day")
        .filter(LifecycleRuleFilter::builder().prefix("uploads/").build())
        .expiration(LifecycleExpiration::builder().days(1).build())
        .status(ExpirationStatus::Enabled)
        .build()
        .map_err(built)?;
    s3.put_bucket_lifecycle_configuration()
        .bucket(bucket)
        .lifecycle_configuration(
            BucketLifecycleConfiguration::builder()
                .rules(rule)
                .build()
                .map_err(built)?,
        )
        .send()
        .await
        .map_err(failed("set the bucket's lifecycle rule"))?;
    Ok(())
}

/// Deletes the tables, and the bucket with every object in it.
pub async fn delete(
    db: &aws_sdk_dynamodb::Client,
    s3: &aws_sdk_s3::Client,
    names: &Names,
) -> Result<(), StoreError> {
    for (table, _) in tables(names) {
        db.delete_table()
            .table_name(table)
            .send()
            .await
            .map_err(failed("delete a table"))?;
    }
    let mut pages = s3
        .list_objects_v2()
        .bucket(&names.bucket)
        .into_paginator()
        .send();
    while let Some(page) = pages.next().await {
        let page = page.map_err(failed("list the bucket"))?;
        for key in page.contents().iter().filter_map(|o| o.key()) {
            s3.delete_object()
                .bucket(&names.bucket)
                .key(key)
                .send()
                .await
                .map_err(failed("empty the bucket"))?;
        }
    }
    s3.delete_bucket()
        .bucket(&names.bucket)
        .send()
        .await
        .map_err(failed("delete the bucket"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backend_creates_eight_tables_and_no_tokens_table() {
        // NOC-295 A: behind API Gateway the URLs of large changes are
        // presigned S3 URLs, so the backend keeps no tokens (NOC-303).
        // NOC-731: the pairing mailbox has a table of its own. NOC-852:
        // the committed stored files have one too.
        let names = Names::with_prefix("p-");
        let created: Vec<&str> = tables(&names).into_iter().map(|(t, _)| t).collect();
        assert_eq!(
            created,
            [
                "p-log",
                "p-changes",
                "p-spaces",
                "p-members",
                "p-person-keys",
                "p-uploads",
                "p-pairing",
                "p-files"
            ]
        );
    }
}
