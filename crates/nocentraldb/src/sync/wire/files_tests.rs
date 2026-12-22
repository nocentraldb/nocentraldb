//! The SDK's messages of stored files (RFC 0007, "Stored files") read as
//! the relay reads them, and the relay's answers and codes read as the SDK
//! reads them: both sides write the same keys.

use ncdb_core::ids::SpaceId;
use ncdb_relay::ErrorCode;
use ncdb_relay::store::FileId;
use ncdb_relay::wire::{self as relay, FileRequest, Part, Request};

use super::super::{Answer, decode, file_copy, mapped_code};
use super::*;

const SPACE: SpaceId = SpaceId([0x05; 16]);
const ID: [u8; 32] = [0x1d; 32];

fn read(bytes: Vec<u8>) -> FileRequest {
    match relay::decode(&bytes).unwrap() {
        Request::File(request) => request,
        _ => panic!("a request of stored files"),
    }
}

#[test]
fn the_relay_reads_the_upload_and_the_commit_a_member_sends() {
    let hashes = [[0x01; 32], [0x02; 32], [0x03; 32]];
    assert_eq!(
        read(file_upload(7, SPACE, ID, 17 * 1024 * 1024, &hashes)),
        FileRequest::Upload {
            req: 7,
            space: SPACE,
            id: FileId(ID),
            size: 17 * 1024 * 1024,
            hashes: hashes.to_vec(),
        }
    );
    assert_eq!(
        read(file_commit(8, SPACE, ID)),
        FileRequest::Commit {
            req: 8,
            space: SPACE,
            id: FileId(ID),
        }
    );
}

#[test]
fn the_member_reads_the_parts_the_relay_asks_for_or_that_it_holds_the_file() {
    let parts = [
        Part {
            n: 0,
            url: "https://parts.example/0".into(),
        },
        Part {
            n: 2,
            url: "https://parts.example/2".into(),
        },
    ];
    let (answer, fit) = relay::file_upload_parts(3, &parts);
    assert_eq!(fit, 2);
    match decode(&answer).unwrap() {
        Answer::FileUpload { req, parts, stored } => {
            assert_eq!(req, 3);
            assert!(!stored);
            assert_eq!(
                parts,
                [
                    (0, "https://parts.example/0".to_owned()),
                    (2, "https://parts.example/2".to_owned())
                ]
            );
        }
        _ => panic!("not a file-upload answer"),
    }
    match decode(&relay::file_upload_stored(4)).unwrap() {
        Answer::FileUpload { req, parts, stored } => {
            assert_eq!((req, parts.len(), stored), (4, 0, true));
        }
        _ => panic!("not a file-upload answer"),
    }
    match decode(&relay::file_commit(5)).unwrap() {
        Answer::FileCommitted { req } => assert_eq!(req, 5),
        _ => panic!("not a file-commit answer"),
    }
}

#[test]
fn the_four_codes_of_stored_files_read_as_the_relay_sent_them() {
    for code in [
        ErrorCode::FileMissing,
        ErrorCode::FileTooLarge,
        ErrorCode::FileMismatch,
        ErrorCode::FileQuota,
    ] {
        match decode(&relay::error(Some(9), code)).unwrap() {
            Answer::Error { code: read, .. } => {
                assert_eq!(mapped_code(&read), code.code(), "{code:?}");
            }
            _ => panic!("not an error"),
        }
    }
}

#[test]
fn the_relay_reads_the_fetch_a_member_sends_and_the_member_reads_its_url_and_size() {
    assert_eq!(
        read(file_fetch(10, SPACE, ID)),
        FileRequest::Fetch {
            req: 10,
            space: SPACE,
            id: FileId(ID),
        }
    );
    match decode(&relay::file_fetch(
        11,
        "https://files.example/f",
        17 * 1024 * 1024,
    ))
    .unwrap()
    {
        Answer::FileFetch { req, url, size } => {
            assert_eq!(req, 11);
            assert_eq!(url, "https://files.example/f");
            assert_eq!(size, 17 * 1024 * 1024);
        }
        _ => panic!("not a file-fetch answer"),
    }
}

#[test]
fn the_relay_reads_the_copy_a_member_sends_and_the_member_reads_its_answer() {
    const TO: SpaceId = SpaceId([0x06; 16]);
    assert_eq!(
        read(file_copy(12, SPACE, TO, ID)),
        FileRequest::Copy {
            req: 12,
            from: SPACE,
            to: TO,
            id: FileId(ID),
        }
    );
    match decode(&relay::file_copy(13)).unwrap() {
        Answer::FileCopied { req } => assert_eq!(req, 13),
        _ => panic!("not a file-copy answer"),
    }
}
