//! The AWS file store finishes what an interrupted call left (RFC 0007,
//! "How stored files go to S3"; NOC-852): a committed file whose
//! multipart upload S3 has not completed, or whose completion's answer was
//! lost, and a copied file whose object S3 has not copied, are finished by
//! the next read of the file; an upload whose multipart upload is gone
//! starts a fresh one; and an item it cannot read in `uploads` fails no
//! other upload. Each test writes the items an interrupted call leaves, as
//! the backend lays them out. Ignored unless an AWS Emulator runs on this
//! machine (docs/aws-emulator.md); the CI job `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

use aws_sdk_dynamodb::primitives::Blob;
use aws_sdk_dynamodb::types::AttributeValue;
use aws_sdk_s3::types::{CompletedMultipartUpload, CompletedPart};
use fresh::{Aws, fresh};
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::conformance::{Backend, FileBackend, block_on};
use ncdb_relay::store::FileId;
use ncdb_relay::store::file::{FileStore, FileUpload, StoredFile};
use ncdb_relay_aws::{AwsStore, file_key, file_upload_key, usage_key};
use sha2::{Digest, Sha256};

const SPACE: SpaceId = SpaceId([0x5a; 16]);
const OTHER: SpaceId = SpaceId([0x5b; 16]);
const FILE: FileId = FileId([0x6c; 32]);
const IDENTITY: [u8; 32] = [0x7d; 32];

fn file(size: u64) -> StoredFile {
    StoredFile {
        size,
        uploader: MemberId([1; 32]),
        committed_at: 1_000,
    }
}

/// Begins an upload of one part of `bytes` into `space` and puts it; its
/// multipart upload.
fn uploaded(aws: &Aws, store: &AwsStore, space: SpaceId, bytes: &[u8]) -> String {
    let upload = FileUpload {
        member: MemberId([1; 32]),
        size: bytes.len() as u64,
        hashes: vec![Sha256::digest(bytes).into()],
        began_at: 10,
    };
    block_on(store.begin_file_upload(space, FILE, upload, 0)).unwrap();
    aws.put_part(store, space, FILE, 0, bytes.to_vec());
    block_on(store.file_upload_id(space, FILE))
        .unwrap()
        .unwrap()
}

fn bin(bytes: &[u8]) -> AttributeValue {
    AttributeValue::B(Blob::new(bytes))
}

fn num(n: u64) -> AttributeValue {
    AttributeValue::N(n.to_string())
}

/// Writes the `files` item of a committed file of `size` bytes in `space`,
/// counted for `IDENTITY`, that still waits for `pending`: `("upload_id",
/// S)` or `("copy_from", B)`.
fn recorded(aws: &Aws, space: SpaceId, size: u64, pending: (&str, AttributeValue)) {
    let put = aws
        .db()
        .put_item()
        .table_name(&aws.names.files)
        .item("space", bin(&space.0))
        .item("id", bin(&FILE.0))
        .item("size", num(size))
        .item("uploader", bin(&[1; 32]))
        .item("committed_at", num(1_000))
        .item("identity", bin(&IDENTITY))
        .item(pending.0, pending.1);
    aws.runtime.block_on(put.send()).unwrap();
}

/// Completes the multipart upload `upload_id` of `FILE` in `space` behind
/// the store's back, as S3 does before an answer gets lost.
fn complete(aws: &Aws, space: SpaceId, upload_id: &str) {
    let s3 = aws.s3();
    let key = file_key(space, FILE);
    let listed = aws
        .runtime
        .block_on(
            s3.list_parts()
                .bucket(&aws.names.bucket)
                .key(&key)
                .upload_id(upload_id)
                .send(),
        )
        .unwrap();
    let parts = listed
        .parts()
        .iter()
        .map(|part| {
            CompletedPart::builder()
                .set_part_number(part.part_number())
                .set_e_tag(part.e_tag().map(str::to_owned))
                .set_checksum_sha256(part.checksum_sha256().map(str::to_owned))
                .build()
        })
        .collect();
    let done = s3
        .complete_multipart_upload()
        .bucket(&aws.names.bucket)
        .key(&key)
        .upload_id(upload_id)
        .multipart_upload(
            CompletedMultipartUpload::builder()
                .set_parts(Some(parts))
                .build(),
        );
    aws.runtime.block_on(done.send()).unwrap();
}

/// The bytes of the object of `FILE` in `space`, if there is one.
fn object(aws: &Aws, space: SpaceId) -> Option<Vec<u8>> {
    let got = aws.runtime.block_on(
        aws.s3()
            .get_object()
            .bucket(&aws.names.bucket)
            .key(file_key(space, FILE))
            .send(),
    );
    let body = got.ok()?.body;
    Some(aws.runtime.block_on(body.collect()).unwrap().to_vec())
}

/// Whether the `files` item of `FILE` in `space` still names a step.
fn waits(aws: &Aws, space: SpaceId) -> bool {
    let got = aws
        .runtime
        .block_on(
            aws.db()
                .get_item()
                .table_name(&aws.names.files)
                .key("space", bin(&space.0))
                .key("id", bin(&FILE.0))
                .consistent_read(true)
                .send(),
        )
        .unwrap();
    let item = got.item.expect("the files item");
    item.contains_key("upload_id") || item.contains_key("copy_from")
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_commit_cut_off_before_s3_completed_is_finished_by_the_next_read() {
    let aws = fresh();
    let store = aws.connect();
    let bytes = vec![0x51; 300];
    let upload_id = uploaded(&aws, &store, SPACE, &bytes);
    recorded(
        &aws,
        SPACE,
        300,
        ("upload_id", AttributeValue::S(upload_id)),
    );

    assert_eq!(
        block_on(store.stored_file(SPACE, FILE)).unwrap(),
        Some(file(300))
    );
    assert_eq!(object(&aws, SPACE), Some(bytes));
    assert!(!waits(&aws, SPACE));
    assert_eq!(block_on(store.file_upload(SPACE, FILE)).unwrap(), None);
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_commit_whose_completion_answer_was_lost_is_finished_by_the_next_read() {
    let aws = fresh();
    let store = aws.connect();
    let bytes = vec![0x52; 300];
    let upload_id = uploaded(&aws, &store, SPACE, &bytes);
    recorded(
        &aws,
        SPACE,
        300,
        ("upload_id", AttributeValue::S(upload_id.clone())),
    );
    complete(&aws, SPACE, &upload_id);

    assert_eq!(
        block_on(store.stored_file(SPACE, FILE)).unwrap(),
        Some(file(300))
    );
    assert_eq!(object(&aws, SPACE), Some(bytes));
    assert!(!waits(&aws, SPACE));
    assert_eq!(block_on(store.file_upload(SPACE, FILE)).unwrap(), None);
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_copy_cut_off_before_s3_copied_is_finished_by_the_next_read() {
    let aws = fresh();
    let store = aws.connect();
    let bytes = vec![0x53; 300];
    let upload_id = uploaded(&aws, &store, SPACE, &bytes);
    complete(&aws, SPACE, &upload_id);
    recorded(&aws, OTHER, 300, ("copy_from", bin(&SPACE.0)));

    assert_eq!(
        block_on(store.stored_file(OTHER, FILE)).unwrap(),
        Some(file(300))
    );
    assert_eq!(object(&aws, OTHER), Some(bytes));
    assert!(!waits(&aws, OTHER));
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn an_upload_whose_multipart_upload_is_gone_starts_a_fresh_one() {
    let aws = fresh();
    let store = aws.connect();
    let bytes = vec![0x54; 300];
    let gone = uploaded(&aws, &store, SPACE, &bytes);
    let abort = aws
        .s3()
        .abort_multipart_upload()
        .bucket(&aws.names.bucket)
        .key(file_key(SPACE, FILE))
        .upload_id(&gone);
    aws.runtime.block_on(abort.send()).unwrap();

    assert!(block_on(store.held_parts(SPACE, FILE)).unwrap().is_empty());
    let fresh_id = block_on(store.file_upload_id(SPACE, FILE))
        .unwrap()
        .unwrap();
    assert_ne!(fresh_id, gone);
    aws.put_part(&store, SPACE, FILE, 0, bytes);
    assert_eq!(block_on(store.held_parts(SPACE, FILE)).unwrap().len(), 1);
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn an_item_of_uploads_the_store_cannot_read_fails_no_other_upload() {
    let aws = fresh();
    let store = aws.connect();
    let broken = aws
        .db()
        .put_item()
        .table_name(&aws.names.uploads)
        .item("id", bin(&file_upload_key(OTHER, FileId([0x7e; 32]))))
        .item("began_at", num(1));
    aws.runtime.block_on(broken.send()).unwrap();

    let upload = FileUpload {
        member: MemberId([1; 32]),
        size: 300,
        hashes: vec![[2; 32]],
        began_at: 10,
    };
    let begun = block_on(store.begin_file_upload(SPACE, FILE, upload.clone(), 5));
    assert_eq!(begun.unwrap(), upload);
}

/// Raises the `file_bytes` count of the `spaces` item under `key` by
/// `size`, as the transaction of a commit or a copy does.
fn count(aws: &Aws, key: Vec<u8>, size: u64) {
    let add = aws
        .db()
        .update_item()
        .table_name(&aws.names.spaces)
        .key("space", bin(&key))
        .update_expression("ADD file_bytes :size")
        .expression_attribute_values(":size", num(size));
    aws.runtime.block_on(add.send()).unwrap();
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_waiting_commit_s3_can_no_longer_complete_is_taken_back_with_its_counts() {
    let aws = fresh();
    let store = aws.connect();
    let gone = uploaded(&aws, &store, SPACE, &[0x55; 300]);
    let abort = aws
        .s3()
        .abort_multipart_upload()
        .bucket(&aws.names.bucket)
        .key(file_key(SPACE, FILE))
        .upload_id(&gone);
    aws.runtime.block_on(abort.send()).unwrap();
    recorded(&aws, SPACE, 300, ("upload_id", AttributeValue::S(gone)));
    count(&aws, SPACE.0.to_vec(), 300);
    count(&aws, usage_key(IDENTITY), 300);

    assert_eq!(block_on(store.stored_file(SPACE, FILE)).unwrap(), None);
    assert_eq!(block_on(store.stored_file(SPACE, FILE)).unwrap(), None);
    assert_eq!(block_on(store.file_usage(IDENTITY)).unwrap(), 0);
    assert_eq!(block_on(store.space_file_bytes(SPACE)).unwrap(), 0);
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_waiting_copy_without_its_source_object_is_taken_back_with_its_counts() {
    let aws = fresh();
    let store = aws.connect();
    recorded(&aws, OTHER, 300, ("copy_from", bin(&SPACE.0)));
    count(&aws, OTHER.0.to_vec(), 300);
    count(&aws, usage_key(IDENTITY), 300);

    assert_eq!(block_on(store.stored_file(OTHER, FILE)).unwrap(), None);
    assert_eq!(block_on(store.stored_file(OTHER, FILE)).unwrap(), None);
    assert_eq!(block_on(store.file_usage(IDENTITY)).unwrap(), 0);
    assert_eq!(block_on(store.space_file_bytes(OTHER)).unwrap(), 0);
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn an_unreadable_upload_of_the_file_counts_as_stale() {
    let aws = fresh();
    let store = aws.connect();
    let broken = aws
        .db()
        .put_item()
        .table_name(&aws.names.uploads)
        .item("id", bin(&file_upload_key(SPACE, FILE)))
        .item("began_at", num(1));
    aws.runtime.block_on(broken.send()).unwrap();

    assert_eq!(block_on(store.file_upload(SPACE, FILE)).unwrap(), None);
    let upload = FileUpload {
        member: MemberId([1; 32]),
        size: 300,
        hashes: vec![[2; 32]],
        began_at: 10,
    };
    let begun = block_on(store.begin_file_upload(SPACE, FILE, upload.clone(), 5));
    assert_eq!(begun.unwrap(), upload);
}
