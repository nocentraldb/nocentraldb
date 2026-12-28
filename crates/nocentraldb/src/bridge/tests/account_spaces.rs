//! The account's spaces through the bridge (NOC-1048; RFC 0010, "The
//! account space"): `account.spaces` answers them, and
//! `account.followSpaces` answers them and sends an `accountSpaces` event
//! whenever they change.

use ncdb_core::cbor::Value;

use super::{event, field, map, ok, opened};

/// The spaces of an answer or an event, each as its id and `held`.
fn spaces(answer: &Value) -> Vec<(Value, Value)> {
    match field(answer, "spaces") {
        Some(Value::Array(spaces)) => spaces
            .iter()
            .map(|space| {
                (
                    field(space, "id").expect("an id").clone(),
                    field(space, "held").expect("held").clone(),
                )
            })
            .collect(),
        other => panic!("no spaces: {other:?}"),
    }
}

#[test]
fn account_spaces_answers_each_space_with_held_and_caught_up() {
    let mut bridge = opened();
    let empty = ok(&mut bridge, "account.spaces", map(&[]));
    assert_eq!(spaces(&empty), Vec::new());
    assert_eq!(field(&empty, "caughtUp"), Some(&Value::Bool(false)));

    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let answer = ok(&mut bridge, "account.spaces", map(&[]));

    assert_eq!(spaces(&answer), vec![(space, Value::Bool(true))]);
    assert_eq!(field(&answer, "caughtUp"), Some(&Value::Bool(false)));
}

#[test]
fn account_follow_spaces_answers_them_and_then_an_event_on_each_change() {
    let mut bridge = opened();
    let events = bridge.events().expect("events once open");
    assert!(
        event(&events, "accountSpaces").is_none(),
        "not followed yet"
    );
    let first = ok(&mut bridge, "account.followSpaces", map(&[]));
    assert_eq!(spaces(&first), Vec::new());
    events.take();

    let space = ok(&mut bridge, "spaces.create", map(&[]));

    let message = event(&events, "accountSpaces").expect("an accountSpaces event");
    let list = field(&message, "spaces").expect("the list");
    assert_eq!(spaces(list), vec![(space, Value::Bool(true))]);
    assert_eq!(field(list, "caughtUp"), Some(&Value::Bool(false)));
    ok(&mut bridge, "close", map(&[]));
}
