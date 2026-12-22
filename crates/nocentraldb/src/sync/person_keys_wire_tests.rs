//! RFC 0007, "The keys of each message" (NOC-1025): the member sends
//! `after` at key 4 of `person-keys` only when it asks for a later page,
//! and reads `next` at key 5 of the answer.

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::ids::SpaceId;

use super::wire::{self, Answer};

fn fields(message: &[u8]) -> BTreeMap<Key, Value> {
    match cbor::decode(message) {
        Ok(Value::Map(map)) => map,
        other => panic!("not a map: {other:?}"),
    }
}

fn answer(next: Option<Value>) -> Vec<u8> {
    let mut map = BTreeMap::from([
        (Key::Unsigned(1), Value::Text("person-keys".to_owned())),
        (Key::Unsigned(2), Value::Unsigned(7)),
        (Key::Unsigned(3), Value::Bytes(vec![3; 16])),
        (Key::Unsigned(4), Value::Array(Vec::new())),
    ]);
    if let Some(next) = next {
        map.insert(Key::Unsigned(5), next);
    }
    cbor::encode(&Value::Map(map))
}

#[test]
fn the_first_request_carries_no_after() {
    let request = fields(&wire::person_keys(7, SpaceId([3; 16]), None));
    assert_eq!(request.get(&Key::Unsigned(4)), None);
    assert_eq!(request.len(), 3);
}

#[test]
fn a_later_request_carries_after_at_key_4() {
    let request = fields(&wire::person_keys(7, SpaceId([3; 16]), Some([9; 16])));
    assert_eq!(
        request.get(&Key::Unsigned(4)),
        Some(&Value::Bytes(vec![9; 16]))
    );
}

#[test]
fn an_answer_reads_next_at_key_5_and_none_without_it() {
    match wire::decode(&answer(Some(Value::Bytes(vec![9; 16])))) {
        Ok(Answer::PersonKeys { req: 7, next, .. }) => assert_eq!(next, Some([9; 16])),
        _ => panic!("not a person-keys answer"),
    }
    match wire::decode(&answer(None)) {
        Ok(Answer::PersonKeys { req: 7, next, .. }) => assert_eq!(next, None),
        _ => panic!("not a person-keys answer"),
    }
}

#[test]
fn a_next_that_is_no_person_key_id_is_unreadable() {
    assert!(wire::decode(&answer(Some(Value::Bytes(vec![9; 15])))).is_err());
}
