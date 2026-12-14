//! RFC 0007, "Stored files": the four requests of stored files as bytes,
//! numbered by RFC 0007's rule: key 1 the type, key 2 the request id, then
//! the fields in the order listed; a part of `file-upload`'s answer is
//! `{1: n, 2: url}`. An answer carries as many part URLs as fit into one
//! message (pm, 2026-12-07, NOC-850). The errors of stored files carry
//! their codes.

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::ids::SpaceId;
use ncdb_relay::ErrorCode;
use ncdb_relay::store::FileId;
use ncdb_relay::wire::{self, FileRequest, Malformed, Part, Request};

fn message(kind: &str, req: Option<u64>, fields: Vec<(u64, Value)>) -> Vec<u8> {
    let mut map = BTreeMap::from([(Key::Unsigned(1), Value::Text(kind.to_owned()))]);
    if let Some(req) = req {
        map.insert(Key::Unsigned(2), Value::Unsigned(req));
    }
    map.extend(fields.into_iter().map(|(k, v)| (Key::Unsigned(k), v)));
    cbor::encode(&Value::Map(map))
}

fn bytes(n: u8, len: usize) -> Value {
    Value::Bytes(vec![n; len])
}

fn decoded(kind: &str, fields: Vec<(u64, Value)>) -> Result<Request, Malformed> {
    wire::decode(&message(kind, Some(7), fields))
}

fn file(request: FileRequest) -> Result<Request, Malformed> {
    Ok(Request::File(request))
}

fn upload_fields() -> Vec<(u64, Value)> {
    vec![
        (3, bytes(1, 16)),
        (4, bytes(2, 32)),
        (5, Value::Unsigned(9_000_000)),
        (6, Value::Array(vec![bytes(3, 32), bytes(4, 32)])),
    ]
}

#[test]
fn the_member_requests_decode() {
    assert_eq!(
        decoded("file-upload", upload_fields()),
        file(FileRequest::Upload {
            req: 7,
            space: SpaceId([1; 16]),
            id: FileId([2; 32]),
            size: 9_000_000,
            hashes: vec![[3; 32], [4; 32]],
        })
    );
    assert_eq!(
        decoded("file-commit", vec![(3, bytes(1, 16)), (4, bytes(2, 32))]),
        file(FileRequest::Commit {
            req: 7,
            space: SpaceId([1; 16]),
            id: FileId([2; 32]),
        })
    );
    assert_eq!(
        decoded("file-fetch", vec![(3, bytes(1, 16)), (4, bytes(2, 32))]),
        file(FileRequest::Fetch {
            req: 7,
            space: SpaceId([1; 16]),
            id: FileId([2; 32]),
        })
    );
    assert_eq!(
        decoded(
            "file-copy",
            vec![(3, bytes(1, 16)), (4, bytes(5, 16)), (5, bytes(2, 32))]
        ),
        file(FileRequest::Copy {
            req: 7,
            from: SpaceId([1; 16]),
            to: SpaceId([5; 16]),
            id: FileId([2; 32]),
        })
    );
}

#[test]
fn each_request_names_its_request_id() {
    let Ok(request) = decoded("file-commit", vec![(3, bytes(1, 16)), (4, bytes(2, 32))]) else {
        panic!("a file-commit");
    };
    assert_eq!(request.req(), Some(7));
}

#[test]
fn a_request_with_a_missing_wrong_or_extra_field_is_malformed() {
    let malformed = Err(Malformed { req: Some(7) });
    let with = |key: u64, value: Option<Value>| {
        let mut fields: BTreeMap<u64, Value> = upload_fields().into_iter().collect();
        match value {
            Some(value) => fields.insert(key, value),
            None => fields.remove(&key),
        };
        decoded("file-upload", fields.into_iter().collect())
    };
    for key in 3..=6 {
        assert_eq!(with(key, None), malformed, "without key {key}");
    }
    assert_eq!(with(3, Some(bytes(1, 15))), malformed);
    assert_eq!(with(4, Some(bytes(2, 31))), malformed);
    assert_eq!(with(5, Some(bytes(0, 8))), malformed);
    assert_eq!(
        with(6, Some(Value::Array(vec![bytes(3, 31)]))),
        malformed,
        "a hash of 31 bytes"
    );
    assert_eq!(
        with(6, Some(bytes(3, 32))),
        malformed,
        "hashes not an array"
    );
    assert_eq!(with(7, Some(Value::Unsigned(1))), malformed, "key 7");
    assert_eq!(
        decoded("file-fetch", vec![(3, bytes(1, 16))]),
        malformed,
        "a fetch without its id"
    );
    assert_eq!(
        wire::decode(&message(
            "file-commit",
            None,
            vec![(3, bytes(1, 16)), (4, bytes(2, 32))]
        )),
        Err(Malformed { req: None }),
        "a commit without a request id"
    );
}

#[test]
fn the_answers_encode() {
    assert_eq!(
        wire::file_upload_stored(7),
        message("file-upload", Some(7), vec![(4, Value::Bool(true))])
    );
    assert_eq!(
        wire::file_commit(7),
        message("file-commit", Some(7), vec![])
    );
    assert_eq!(
        wire::file_fetch(7, "https://relay/files/ab", 9_000_000),
        message(
            "file-fetch",
            Some(7),
            vec![
                (3, Value::Text("https://relay/files/ab".into())),
                (4, Value::Unsigned(9_000_000)),
            ]
        )
    );
    assert_eq!(wire::file_copy(7), message("file-copy", Some(7), vec![]));
}

#[test]
fn an_upload_answer_carries_its_parts() {
    let parts = [
        Part {
            n: 0,
            url: "https://relay/parts/aa".into(),
        },
        Part {
            n: 2,
            url: "https://relay/parts/bb".into(),
        },
    ];
    let part = |n: u64, url: &str| {
        Value::Map(BTreeMap::from([
            (Key::Unsigned(1), Value::Unsigned(n)),
            (Key::Unsigned(2), Value::Text(url.into())),
        ]))
    };
    assert_eq!(
        wire::file_upload_parts(7, &parts),
        (
            message(
                "file-upload",
                Some(7),
                vec![(
                    3,
                    Value::Array(vec![
                        part(0, "https://relay/parts/aa"),
                        part(2, "https://relay/parts/bb"),
                    ])
                )]
            ),
            2
        )
    );
}

/// A presigned URL runs to more than a kilobyte, so 129 of them never fit
/// into one message: the answer carries as many as fit, the first always.
#[test]
fn an_upload_answer_carries_as_many_parts_as_fit_into_one_message() {
    let parts: Vec<Part> = (0..129)
        .map(|n| Part {
            n,
            url: format!("https://bucket.s3.amazonaws.com/{n}?{}", "x".repeat(1400)),
        })
        .collect();
    let (bytes, fit) = wire::file_upload_parts(7, &parts);
    assert!(bytes.len() <= wire::MAX_MESSAGE, "{}", bytes.len());
    assert!(fit > 1 && fit < parts.len(), "{fit}");
    // It stops only when the next part would not fit, give or take the 8
    // bytes an array's length may still grow: a part's encoding is longer
    // than its URL.
    let next = parts[fit].url.len();
    assert!(
        bytes.len() + next + 8 > wire::MAX_MESSAGE,
        "one more would fit"
    );
}

#[test]
fn the_errors_of_stored_files_carry_their_codes() {
    assert_eq!(ErrorCode::FileMissing.code(), "file_missing");
    assert_eq!(ErrorCode::FileTooLarge.code(), "file_too_large");
    assert_eq!(ErrorCode::FileMismatch.code(), "file_mismatch");
    assert_eq!(ErrorCode::FileQuota.code(), "file_quota");
}
