//! RFC 0019, "In the protocol" and "The challenge": `challenge-pairing`,
//! `pairing-challenge`, the positions in `pairing-posted` and the reason
//! `"challenged"` as bytes. The positions travel as an array of two
//! unsigned integers, different, from 1 to 32, in increasing order; any
//! other shape is `malformed` (pm, 2026-12-17, NOC-934).

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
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

fn id() -> Value {
    Value::Bytes(vec![5; 16])
}

fn positions(items: &[u64]) -> Value {
    Value::Array(items.iter().map(|p| Value::Unsigned(*p)).collect())
}

fn challenge(fields: Vec<(u64, Value)>) -> Result<Request, Malformed> {
    wire::decode(&message("challenge-pairing", Some(7), fields))
}

#[test]
fn challenge_pairing_decodes_with_its_two_positions() {
    assert_eq!(
        challenge(vec![(3, id()), (4, positions(&[3, 17]))]),
        Ok(Request::Pairing(PairingRequest::ChallengePairing {
            req: 7,
            id: RequestId([5; 16]),
            positions: [3, 17],
        }))
    );
    assert_eq!(
        challenge(vec![(3, id()), (4, positions(&[1, 32]))]),
        Ok(Request::Pairing(PairingRequest::ChallengePairing {
            req: 7,
            id: RequestId([5; 16]),
            positions: [1, 32],
        }))
    );
}

#[test]
fn positions_of_another_shape_are_malformed() {
    let malformed = Err(Malformed { req: Some(7) });
    for bad in [
        positions(&[3]),
        positions(&[3, 17, 20]),
        positions(&[17, 3]),
        positions(&[3, 3]),
        positions(&[0, 3]),
        positions(&[3, 33]),
        Value::Bytes(vec![3, 17]),
        Value::Array(vec![Value::Unsigned(3), Value::Text("17".into())]),
    ] {
        assert_eq!(challenge(vec![(3, id()), (4, bad)]), malformed);
    }
    assert_eq!(challenge(vec![(3, id())]), malformed);
    assert_eq!(
        challenge(vec![
            (3, Value::Bytes(vec![5; 15])),
            (4, positions(&[3, 17]))
        ]),
        malformed
    );
    assert_eq!(
        challenge(vec![
            (3, id()),
            (4, positions(&[3, 17])),
            (5, Value::Unsigned(1))
        ]),
        malformed
    );
    assert_eq!(
        wire::decode(&message(
            "challenge-pairing",
            None,
            vec![(3, id()), (4, positions(&[3, 17]))]
        )),
        Err(Malformed { req: None })
    );
}

#[test]
fn pairing_challenge_and_pairing_posted_carry_the_positions() {
    assert_eq!(
        wire::pairing_challenge(RequestId([5; 16]), [3, 17]),
        message(
            "pairing-challenge",
            None,
            vec![(3, id()), (4, positions(&[3, 17]))]
        )
    );
    assert_eq!(
        wire::pairing_posted(7, RequestId([5; 16]), 1_700_000_600_000, Some([3, 17])),
        message(
            "pairing-posted",
            Some(7),
            vec![
                (3, id()),
                (4, Value::Unsigned(1_700_000_600_000)),
                (5, positions(&[3, 17]))
            ]
        )
    );
    // Absent until challenged.
    assert_eq!(
        wire::pairing_posted(7, RequestId([5; 16]), 1_700_000_600_000, None),
        message(
            "pairing-posted",
            Some(7),
            vec![(3, id()), (4, Value::Unsigned(1_700_000_600_000))]
        )
    );
}

#[test]
fn a_request_closes_for_the_other_devices_as_challenged() {
    assert_eq!(Closed::Challenged.reason(), "challenged");
    assert_eq!(
        wire::pairing_closed(RequestId([5; 16]), Closed::Challenged),
        message(
            "pairing-closed",
            None,
            vec![(3, id()), (4, Value::Text("challenged".to_owned()))]
        )
    );
}

#[test]
fn the_challenge_has_its_type() {
    let request = PairingRequest::ChallengePairing {
        req: 9,
        id: RequestId([5; 16]),
        positions: [3, 17],
    };
    assert_eq!(request.req(), 9);
    assert_eq!(request.kind(), "challenge-pairing");
}
