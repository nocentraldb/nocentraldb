//! RFC 0019, "In the protocol": the pairing messages as bytes, numbered by
//! RFC 0007's rule: key 1 the type, key 2 the request id where there is
//! one, then the fields in the order listed. A certificate and a mailbox
//! record travel as the bytes of their canonical maps.

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::ids::MemberId;
use ncdb_relay::ErrorCode;
use ncdb_relay::store::pairing::RequestId;
use ncdb_relay::wire::{self, Closed, Malformed, PairingRequest, Request};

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

fn pairing(request: PairingRequest) -> Result<Request, Malformed> {
    Ok(Request::Pairing(request))
}

#[test]
fn the_member_requests_decode() {
    assert_eq!(
        decoded("mailbox", vec![(3, bytes(1, 32))]),
        pairing(PairingRequest::Mailbox {
            req: 7,
            identity: [1; 32]
        })
    );
    assert_eq!(
        decoded(
            "follow-mailbox",
            vec![(3, bytes(2, 150)), (4, bytes(3, 220))]
        ),
        pairing(PairingRequest::FollowMailbox {
            req: 7,
            certificate: vec![2; 150],
            record: vec![3; 220],
        })
    );
    assert_eq!(
        decoded("unfollow-mailbox", vec![]),
        pairing(PairingRequest::UnfollowMailbox { req: 7 })
    );
    assert_eq!(
        decoded(
            "request-pairing",
            vec![(3, bytes(1, 32)), (4, bytes(4, 317))]
        ),
        pairing(PairingRequest::RequestPairing {
            req: 7,
            identity: [1; 32],
            sealed: vec![4; 317],
        })
    );
    assert_eq!(
        decoded("wait-pairing", vec![(3, bytes(1, 32))]),
        pairing(PairingRequest::WaitPairing {
            req: 7,
            identity: [1; 32]
        })
    );
    assert_eq!(
        decoded(
            "answer-pairing",
            vec![(3, bytes(5, 16)), (4, bytes(6, 398))]
        ),
        pairing(PairingRequest::AnswerPairing {
            req: 7,
            id: RequestId([5; 16]),
            sealed: Some(vec![6; 398]),
        })
    );
    assert_eq!(
        decoded("answer-pairing", vec![(3, bytes(5, 16))]),
        pairing(PairingRequest::AnswerPairing {
            req: 7,
            id: RequestId([5; 16]),
            sealed: None,
        })
    );
    assert_eq!(
        decoded("send-pairing", vec![(3, bytes(8, 32)), (4, bytes(6, 398))]),
        pairing(PairingRequest::SendPairing {
            req: 7,
            member: MemberId([8; 32]),
            sealed: vec![6; 398],
        })
    );
    assert_eq!(
        decoded("pairing-status", vec![(3, bytes(5, 16))]),
        pairing(PairingRequest::PairingStatus {
            req: 7,
            id: RequestId([5; 16])
        })
    );
    assert_eq!(
        decoded("withdraw-pairing", vec![(3, bytes(5, 16))]),
        pairing(PairingRequest::WithdrawPairing {
            req: 7,
            id: RequestId([5; 16])
        })
    );
    let request = decoded("withdraw-pairing", vec![(3, bytes(5, 16))]).unwrap();
    assert_eq!(request.req(), Some(7));
}

#[test]
fn a_missing_field_a_wrong_length_or_an_extra_key_is_malformed() {
    let malformed = Err(Malformed { req: Some(7) });
    assert_eq!(decoded("mailbox", vec![]), malformed);
    assert_eq!(decoded("mailbox", vec![(3, bytes(1, 31))]), malformed);
    assert_eq!(
        decoded("wait-pairing", vec![(3, bytes(1, 32)), (4, bytes(1, 1))]),
        malformed
    );
    assert_eq!(
        decoded("pairing-status", vec![(3, bytes(5, 15))]),
        malformed
    );
    assert_eq!(decoded("send-pairing", vec![(3, bytes(8, 32))]), malformed);
    assert_eq!(
        decoded(
            "follow-mailbox",
            vec![(3, Value::Unsigned(1)), (4, bytes(3, 2))]
        ),
        malformed
    );
    // Without a request id.
    let bare = message("mailbox", None, vec![(3, bytes(1, 32))]);
    assert_eq!(wire::decode(&bare), Err(Malformed { req: None }));
}

#[test]
fn the_relay_messages_encode() {
    assert_eq!(
        wire::mailbox(7, &[1; 32], &[3; 220]),
        message(
            "mailbox",
            Some(7),
            vec![(3, bytes(1, 32)), (4, bytes(3, 220))]
        )
    );
    assert_eq!(
        wire::pairing_posted(7, RequestId([5; 16]), 1_700_000_600_000, None),
        message(
            "pairing-posted",
            Some(7),
            vec![(3, bytes(5, 16)), (4, Value::Unsigned(1_700_000_600_000))]
        )
    );
    assert_eq!(
        wire::pairing_request(
            RequestId([5; 16]),
            MemberId([8; 32]),
            1_700_000_000_000,
            1_700_000_600_000,
            &[4; 317]
        ),
        message(
            "pairing-request",
            None,
            vec![
                (3, bytes(5, 16)),
                (4, bytes(8, 32)),
                (5, Value::Unsigned(1_700_000_000_000)),
                (6, Value::Unsigned(1_700_000_600_000)),
                (7, bytes(4, 317)),
            ]
        )
    );
    assert_eq!(
        wire::pairing_answer(None, RequestId([5; 16]), Some(&[6; 398])),
        message(
            "pairing-answer",
            None,
            vec![(3, bytes(5, 16)), (4, bytes(6, 398))]
        )
    );
    assert_eq!(
        wire::pairing_answer(Some(7), RequestId([5; 16]), None),
        message("pairing-answer", Some(7), vec![(3, bytes(5, 16))])
    );
    let closed = |reason: Closed, text: &str| {
        assert_eq!(
            wire::pairing_closed(RequestId([5; 16]), reason),
            message(
                "pairing-closed",
                None,
                vec![(3, bytes(5, 16)), (4, Value::Text(text.to_owned()))]
            )
        );
    };
    closed(Closed::Answered, "answered");
    closed(Closed::Declined, "declined");
    closed(Closed::Withdrawn, "withdrawn");
    closed(Closed::Lapsed, "lapsed");
    closed(Closed::Replaced, "replaced");
}

#[test]
fn the_two_new_codes_and_a_retry_after() {
    assert_eq!(ErrorCode::UnknownMailbox.code(), "unknown_mailbox");
    assert_eq!(ErrorCode::UnknownRequest.code(), "unknown_request");
    assert_eq!(
        wire::error_after(Some(7), ErrorCode::RateLimited, Some(540)),
        message(
            "error",
            Some(7),
            vec![
                (3, Value::Text("rate_limited".to_owned())),
                (4, Value::Unsigned(540))
            ]
        )
    );
    assert_eq!(
        wire::error_after(Some(7), ErrorCode::RateLimited, None),
        wire::error(Some(7), ErrorCode::RateLimited)
    );
}
