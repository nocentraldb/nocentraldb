//! `space.references` through the bridge (RFC 0018, "An end that moves";
//! Carsten, 2026-11-29, NOC-622 Q2 A, Q3): `references.throughTraces`
//! answers each reference the space reads through a trace, as `{
//! collection, id, field, now: { space, id } }`, and `references.follow`
//! writes the ones it is given, answering the write's `{ change, ids }`.
//! The move is the Rust SDK's here, as the TypeScript SDK's comes with its
//! own ticket.

use ncdb_core::cbor::Value;

use super::fields::{op, opened_with, write};
use super::{Bridge, LOCK, as_text, code, field, map, now, ok, text};
use crate::id::{ObjectId, SpaceId};

/// A new object of `collection` in `space` with `values`, as its id.
fn made(bridge: &mut Bridge, space: &Value, collection: &str, values: Value) -> Value {
    write(bridge, space, vec![op("create", collection, None, values)]).remove(0)
}

fn reference(space: &Value, id: &Value) -> Value {
    map(&[("space", space.clone()), ("id", id.clone())])
}

/// Moves the project `id` of `from` to `to` with the Rust SDK.
fn move_project(bridge: &Bridge, from: &Value, id: &Value, to: &Value) {
    let db = bridge.db.as_ref().unwrap();
    let space =
        |value: &Value| now(db.spaces().get(as_text(value).parse::<SpaceId>().unwrap())).unwrap();
    let (from, to) = (space(from), space(to));
    let id: ObjectId = as_text(id).parse().unwrap();
    let project = now(from.get("projects", id)).unwrap().unwrap();
    now(from.move_objects(&[project], &to)).unwrap();
}

fn stale(bridge: &mut Bridge, space: &Value) -> Vec<Value> {
    match ok(
        bridge,
        "references.throughTraces",
        map(&[("space", space.clone())]),
    ) {
        Value::Array(entries) => entries,
        other => panic!("not a list: {other:?}"),
    }
}

#[test]
fn a_reference_through_a_trace_is_listed_and_followed() {
    let mut bridge = opened_with(LOCK);
    let personal = ok(&mut bridge, "spaces.create", map(&[]));
    let shared = ok(&mut bridge, "spaces.create", map(&[]));
    let other = ok(&mut bridge, "spaces.create", map(&[]));
    let p = made(
        &mut bridge,
        &shared,
        "projects",
        map(&[("name", text("p"))]),
    );
    let t = made(
        &mut bridge,
        &personal,
        "tasks",
        map(&[("customer", reference(&shared, &p))]),
    );
    move_project(&bridge, &shared, &p, &other);

    let listed = stale(&mut bridge, &personal);

    assert_eq!(
        listed,
        vec![map(&[
            ("collection", text("tasks")),
            ("id", t.clone()),
            ("field", text("customer")),
            ("now", reference(&other, &p)),
        ])]
    );
    let followed = ok(
        &mut bridge,
        "references.follow",
        map(&[
            ("space", personal.clone()),
            ("stale", Value::Array(listed.clone())),
        ]),
    );
    assert_eq!(field(&followed, "ids"), Some(&Value::Array(Vec::new())));
    assert!(stale(&mut bridge, &personal).is_empty());
    let refused = code(
        &mut bridge,
        "references.follow",
        map(&[("space", personal.clone()), ("stale", Value::Array(listed))]),
    );
    assert_eq!(refused, "invalidValue");
}

#[test]
fn following_an_edge_end_answers_the_new_edges_id() {
    let mut bridge = opened_with(LOCK);
    let personal = ok(&mut bridge, "spaces.create", map(&[]));
    let shared = ok(&mut bridge, "spaces.create", map(&[]));
    let other = ok(&mut bridge, "spaces.create", map(&[]));
    let p = made(
        &mut bridge,
        &shared,
        "projects",
        map(&[("name", text("p"))]),
    );
    let a = made(&mut bridge, &personal, "areas", map(&[("name", text("a"))]));
    let e = made(
        &mut bridge,
        &personal,
        "projectAreas",
        map(&[
            ("project", reference(&shared, &p)),
            ("area", reference(&personal, &a)),
        ]),
    );
    move_project(&bridge, &shared, &p, &other);
    let listed = stale(&mut bridge, &personal);

    let followed = ok(
        &mut bridge,
        "references.follow",
        map(&[("space", personal.clone()), ("stale", Value::Array(listed))]),
    );

    let again = made(
        &mut bridge,
        &personal,
        "projectAreas",
        map(&[
            ("project", reference(&other, &p)),
            ("area", reference(&personal, &a)),
        ]),
    );
    assert_eq!(
        field(&followed, "ids"),
        Some(&Value::Array(vec![again.clone()]))
    );
    assert_ne!(again, e);
}
