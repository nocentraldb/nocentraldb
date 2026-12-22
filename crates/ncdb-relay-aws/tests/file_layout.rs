//! The AWS backend's layout of the spaces' file stores (RFC 0007, "Tables
//! and keys" and "How stored files go to S3"; NOC-852): a committed file
//! is an S3 object under `files/<space id>/<file id>` and an item of the
//! table `<prefix>files`, keyed by space id and file id. An upload in
//! progress is an item of `uploads` under the space id and the file id, 48
//! bytes, which no 16-byte upload id can be. An identity's stored bytes
//! are an item of `spaces` under its 32 bytes and the byte `f`, which no
//! space id, guest item, statement (`s`) or admission (`a`) item can be.
//! The schema creates the `files` table.

#[path = "backend/fresh.rs"]
mod fresh;

use aws_sdk_dynamodb::types::TableStatus;
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::FileId;
use ncdb_relay_aws::{Names, file_key, file_upload_key, usage_key};

#[test]
fn a_committed_files_object_is_under_its_space_and_id() {
    let key = file_key(SpaceId([0x0a; 16]), FileId([0xfb; 32]));
    assert_eq!(
        key,
        format!("files/{}/{}", "0a".repeat(16), "fb".repeat(32))
    );
}

#[test]
fn a_file_uploads_item_key_is_the_space_and_the_file_id() {
    let key = file_upload_key(SpaceId([1; 16]), FileId([2; 32]));
    assert_eq!(key.len(), 48);
    assert_eq!(&key[..16], &[1; 16]);
    assert_eq!(&key[16..], &[2; 32]);
}

#[test]
fn an_identitys_usage_item_key_ends_in_f() {
    let key = usage_key([7; 32]);
    assert_eq!(key.len(), 33);
    assert_eq!(&key[..32], &[7; 32]);
    assert_eq!(key[32], b'f');
}

#[test]
fn the_files_table_takes_the_prefix() {
    assert_eq!(Names::with_prefix("ncdb-prod-").files, "ncdb-prod-files");
}

#[test]
#[ignore = "needs the AWS Emulator on this machine, with telemetry off: see docs/aws-emulator.md"]
fn the_schema_creates_the_files_table_keyed_by_space_and_id() {
    let aws = fresh::fresh();
    let table = aws
        .runtime
        .block_on(
            aws.db()
                .describe_table()
                .table_name(&aws.names.files)
                .send(),
        )
        .unwrap()
        .table
        .unwrap();
    assert_eq!(table.table_status, Some(TableStatus::Active));
    let keys: Vec<(String, String)> = table
        .key_schema()
        .iter()
        .map(|k| {
            (
                k.attribute_name().to_owned(),
                k.key_type().as_str().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        keys,
        [
            ("space".to_owned(), "HASH".to_owned()),
            ("id".to_owned(), "RANGE".to_owned())
        ]
    );
}
