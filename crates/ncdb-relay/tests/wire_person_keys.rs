//! RFC 0007, "The keys of each message" (NOC-1025): `person-keys` takes
//! an optional `after` at key 4, a person-key id, and its answer carries
//! `next` at key 5 only when more records follow.

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::ids::SpaceId;
use ncdb_relay::store::PersonKeyId;
use ncdb_relay::wire::{self, Malformed, Request};

fn message(kind: &str, req: Option<u64>, fields: Vec<(u64, Value)>) -> Vec<u8> {
    let mut map = BTreeMap::from([(Key::Unsigned(1), Value::Text(kind.to_owned()))]);
    if let Some(req) = req {
        map.insert(Key::Unsigned(2), Value::Unsigned(req));
    }
    map.extend(fields.into_iter().map(|(k, v)| (Key::Unsigned(k), v)));
    cbor::encode(&Value::Map(map))
}

fn space() -> Value {
    Value::Bytes(vec![3; 16])
}

fn request(fields: Vec<(u64, Value)>) -> Result<Request, Malformed> {
    wire::decode(&message("person-keys", Some(7), fields))
}

fn fields(answer: &[u8]) -> BTreeMap<Key, Value> {
    match cbor::decode(answer) {
        Ok(Value::Map(map)) => map,
        other => panic!("not a map: {other:?}"),
    }
}

#[test]
fn a_request_without_after_asks_for_the_first_page() {
    assert_eq!(
        request(vec![(3, space())]),
        Ok(Request::PersonKeys {
            req: 7,
            space: SpaceId([3; 16]),
            after: None,
        })
    );
}

#[test]
fn a_request_with_after_asks_for_the_page_after_that_person_key_id() {
    assert_eq!(
        request(vec![(3, space()), (4, Value::Bytes(vec![9; 16]))]),
        Ok(Request::PersonKeys {
            req: 7,
            space: SpaceId([3; 16]),
            after: Some(PersonKeyId([9; 16])),
        })
    );
}

#[test]
fn an_after_that_is_no_person_key_id_is_malformed() {
    for bad in [
        Value::Bytes(vec![9; 15]),
        Value::Bytes(vec![9; 17]),
        Value::Unsigned(9),
    ] {
        assert_eq!(
            request(vec![(3, space()), (4, bad)]),
            Err(Malformed { req: Some(7) })
        );
    }
}

#[test]
fn an_answer_carries_next_at_key_5_only_when_more_records_follow() {
    let space = SpaceId([3; 16]);
    let last = fields(&wire::person_keys(7, space, &[], None));
    assert_eq!(last.get(&Key::Unsigned(5)), None);
    assert_eq!(last.get(&Key::Unsigned(4)), Some(&Value::Array(Vec::new())));
    let more = fields(&wire::person_keys(
        7,
        space,
        &[],
        Some(PersonKeyId([9; 16])),
    ));
    assert_eq!(
        more.get(&Key::Unsigned(5)),
        Some(&Value::Bytes(vec![9; 16]))
    );
}
