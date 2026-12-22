//! What the AWS backend's file store keeps in S3 (RFC 0007, "How stored
//! files go to S3"; NOC-852): a commit completes the upload's multipart
//! upload into the object under `files/<space id>/<file id>`, a copy is
//! S3's own copy under the other space's key, and a commit S3 cannot
//! complete changes nothing. Ignored unless an AWS Emulator runs on this
//! machine (docs/aws-emulator.md); the CI job `aws-emulator` runs them.

#[path = "backend/fresh.rs"]
mod fresh;

use fresh::{Aws, fresh};
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::conformance::{Backend, FileBackend, block_on};
use ncdb_relay::store::FileId;
use ncdb_relay::store::file::{Charge, FileStore, FileUpload, Recorded, StoredFile};
use ncdb_relay_aws::{AwsStore, file_key};
use sha2::{Digest, Sha256};

const SPACE: SpaceId = SpaceId([0x5a; 16]);
const OTHER: SpaceId = SpaceId([0x5b; 16]);
const FILE: FileId = FileId([0x6c; 32]);
const IDENTITY: [u8; 32] = [0x7d; 32];

fn charge() -> Charge {
    Charge {
        identity: IDENTITY,
        limit: None,
    }
}

fn stored(size: u64) -> StoredFile {
    StoredFile {
        size,
        uploader: MemberId([1; 32]),
        committed_at: 1_000,
    }
}

/// Begins an upload of `parts` into `SPACE` and puts each part.
fn uploaded(aws: &Aws, store: &AwsStore, parts: &[Vec<u8>]) {
    let upload = FileUpload {
        member: MemberId([1; 32]),
        size: parts.iter().map(|part| part.len() as u64).sum(),
        hashes: parts
            .iter()
            .map(|part| Sha256::digest(part).into())
            .collect(),
        began_at: 10,
    };
    block_on(store.begin_file_upload(SPACE, FILE, upload, 0)).unwrap();
    for (n, part) in (0..).zip(parts) {
        aws.put_part(store, SPACE, FILE, n, part.clone());
    }
}

/// The bytes of the object under `key`, if there is one.
fn object(aws: &Aws, key: String) -> Option<Vec<u8>> {
    let got = aws.runtime.block_on(
        aws.s3()
            .get_object()
            .bucket(&aws.names.bucket)
            .key(key)
            .send(),
    );
    let body = got.ok()?.body;
    Some(aws.runtime.block_on(body.collect()).unwrap().to_vec())
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_committed_file_is_the_object_under_its_key() {
    let aws = fresh();
    let store = aws.connect();
    let bytes = vec![0x42; 300];
    uploaded(&aws, &store, std::slice::from_ref(&bytes));
    let recorded = block_on(store.commit_file(SPACE, FILE, stored(300), charge()));
    assert_eq!(recorded.unwrap(), Recorded::Recorded);
    assert_eq!(object(&aws, file_key(SPACE, FILE)), Some(bytes));
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_copy_is_the_object_under_the_other_spaces_key() {
    let aws = fresh();
    let store = aws.connect();
    let bytes = vec![0x43; 300];
    uploaded(&aws, &store, std::slice::from_ref(&bytes));
    block_on(store.commit_file(SPACE, FILE, stored(300), charge())).unwrap();
    let copied = block_on(store.copy_file(SPACE, OTHER, FILE, stored(300), charge()));
    assert_eq!(copied.unwrap(), Recorded::Recorded);
    assert_eq!(object(&aws, file_key(OTHER, FILE)), Some(bytes));
}

/// S3 completes a multipart upload only when every part but the last holds
/// at least 5 MiB; the relay's parts hold 8 MiB. Two small parts make the
/// completion fail after the record, which the store then takes back.
#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_commit_s3_cannot_complete_changes_nothing() {
    let aws = fresh();
    let store = aws.connect();
    uploaded(&aws, &store, &[vec![0x44; 100], vec![0x45; 100]]);
    let commit = block_on(store.commit_file(SPACE, FILE, stored(200), charge()));
    assert!(commit.is_err(), "{commit:?}");
    let fresh_store = aws.connect();
    assert_eq!(
        block_on(fresh_store.stored_file(SPACE, FILE)).unwrap(),
        None
    );
    assert!(
        block_on(fresh_store.file_upload(SPACE, FILE))
            .unwrap()
            .is_some()
    );
    assert_eq!(
        block_on(fresh_store.held_parts(SPACE, FILE)).unwrap().len(),
        2
    );
    assert_eq!(block_on(fresh_store.file_usage(IDENTITY)).unwrap(), 0);
    assert_eq!(block_on(fresh_store.space_file_bytes(SPACE)).unwrap(), 0);
    assert_eq!(object(&aws, file_key(SPACE, FILE)), None);
}

/// A file of more than one part, as the relay's parts of 8 MiB make it:
/// S3 completes it only when every part but the last holds 5 MiB or more.
#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_file_of_several_parts_is_the_object_of_its_parts_in_order() {
    let aws = fresh();
    let store = aws.connect();
    let first: Vec<u8> = (0..5u32 << 20).map(|i| (i % 251) as u8).collect();
    let last = vec![0x46; 1000];
    uploaded(&aws, &store, &[first.clone(), last.clone()]);
    let size = (first.len() + last.len()) as u64;
    let recorded = block_on(store.commit_file(SPACE, FILE, stored(size), charge()));
    assert_eq!(recorded.unwrap(), Recorded::Recorded);
    assert_eq!(
        object(&aws, file_key(SPACE, FILE)),
        Some([first, last].concat())
    );
}

/// A large file's parts take more than one page of `ListParts`: the store
/// reads every page.
#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn the_parts_of_a_large_upload_are_held_across_pages() {
    let aws = fresh();
    let store = aws.connect();
    let parts: Vec<Vec<u8>> = (0..105u32).map(|n| n.to_be_bytes().to_vec()).collect();
    uploaded(&aws, &store, &parts);
    let held = block_on(store.held_parts(SPACE, FILE)).unwrap();
    assert_eq!(held.len(), 105);
    assert_eq!(held.get(&104).map(|part| part.size), Some(4));
}
