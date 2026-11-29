//! References reached through a trace (RFC 0018, "An end that moves"):
//! `space.references().through_traces()` lists, per space, the references
//! in this member's copies whose target it reads through the trace of a
//! move, with the space the traces lead to, and `follow(&stale)` writes
//! them with that space in one write. An end of an edge is followed by
//! replacing the edge: the write deletes it and creates the edge of the new
//! ends, its fields copied, and gives the new edge's id (Carsten,
//! 2026-11-29, NOC-622 Q2 A, Q3).

mod support;

use nocentraldb::{ErrorCode, Object, ObjectId, Reference, Space, SpaceId, StaleReference, Value};
use support::{now, open};

fn read(space: &Space, collection: &str, id: ObjectId) -> Object {
    now(space.get(collection, id)).unwrap().unwrap()
}

fn project(space: &Space) -> ObjectId {
    now(space.create("projects", [("name", Value::from("Launch"))]))
        .unwrap()
        .ids[0]
}

fn task_for(space: &Space, customer: Reference) -> ObjectId {
    now(space.create("tasks", [("customer", Value::from(customer))]))
        .unwrap()
        .ids[0]
}

fn moved(from: &Space, collection: &str, id: ObjectId, to: &Space) {
    now(from.move_objects(&[read(from, collection, id)], to)).unwrap();
}

/// Each listed reference as `(collection, id, field, now)`.
fn listed(stale: &[StaleReference]) -> Vec<(String, ObjectId, String, Reference)> {
    stale
        .iter()
        .map(|s| (s.collection.clone(), s.id, s.field.clone(), s.now))
        .collect()
}

fn stale(space: &Space) -> Vec<StaleReference> {
    now(space.references().through_traces()).unwrap()
}

fn entry(
    collection: &str,
    id: ObjectId,
    field: &str,
    space: SpaceId,
    target: ObjectId,
) -> (String, ObjectId, String, Reference) {
    (
        collection.to_owned(),
        id,
        field.to_owned(),
        Reference::new(space, target),
    )
}

#[test]
fn a_reference_whose_target_moved_is_listed_with_the_space_it_names_now() {
    let db = open();
    let (personal, shared, other) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let p = project(&shared);
    let t = task_for(&personal, Reference::new(shared.id(), p));
    assert!(stale(&personal).is_empty(), "nothing moved yet");

    moved(&shared, "projects", p, &other);

    assert_eq!(
        listed(&stale(&personal)),
        vec![entry("tasks", t, "customer", other.id(), p)]
    );
}

#[test]
fn an_in_space_reference_to_a_moved_target_is_listed_too() {
    let db = open();
    let (shared, other) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let p = project(&shared);
    let t = task_for(&shared, Reference::new(shared.id(), p));

    moved(&shared, "projects", p, &other);

    assert_eq!(
        listed(&stale(&shared)),
        vec![entry("tasks", t, "customer", other.id(), p)]
    );
}

#[test]
fn the_traces_of_two_moves_lead_to_the_space_the_target_is_in_now() {
    let db = open();
    let (personal, shared, second, third) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let p = project(&shared);
    let t = task_for(&personal, Reference::new(shared.id(), p));

    moved(&shared, "projects", p, &second);
    moved(&second, "projects", p, &third);

    assert_eq!(
        listed(&stale(&personal)),
        vec![entry("tasks", t, "customer", third.id(), p)]
    );
}

#[test]
fn follow_writes_each_listed_reference_with_the_space_it_names_now_in_one_write() {
    let db = open();
    let (personal, shared, other) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let (p, q) = (project(&shared), project(&shared));
    let t = task_for(&personal, Reference::new(shared.id(), p));
    let u = task_for(&personal, Reference::new(shared.id(), q));
    now(shared.move_objects(
        &[read(&shared, "projects", p), read(&shared, "projects", q)],
        &other,
    ))
    .unwrap();

    let written = now(personal.references().follow(&stale(&personal))).unwrap();

    assert!(written.ids.is_empty(), "no edge was replaced");
    assert_eq!(
        read(&personal, "tasks", t)
            .get::<Reference>("customer")
            .unwrap(),
        Some(Reference::new(other.id(), p))
    );
    assert_eq!(
        read(&personal, "tasks", u)
            .get::<Reference>("customer")
            .unwrap(),
        Some(Reference::new(other.id(), q))
    );
    assert!(stale(&personal).is_empty());
}

#[test]
fn follow_refuses_a_reference_that_is_not_on_the_list_and_writes_nothing() {
    let db = open();
    let (personal, shared, second, third) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let (p, q) = (project(&shared), project(&shared));
    let t = task_for(&personal, Reference::new(shared.id(), p));
    task_for(&personal, Reference::new(shared.id(), q));
    moved(&shared, "projects", p, &second);
    let before = stale(&personal);
    moved(&second, "projects", p, &third);
    moved(&shared, "projects", q, &second);
    // The entry of `t` now names `second`, where the list leads to `third`.
    let mut list = before;
    list.extend(stale(&personal).into_iter().filter(|s| s.id != t));

    let refused = now(personal.references().follow(&list)).unwrap_err();

    assert_eq!(refused.code(), ErrorCode::InvalidValue);
    assert_eq!(stale(&personal).len(), 2, "nothing was written");
}

/// An edge in `personal` between a project of `shared` and an area of
/// `personal`, with the note "filed".
fn filing(personal: &Space, shared: &Space) -> (ObjectId, ObjectId, ObjectId) {
    let p = project(shared);
    let a = now(personal.create("areas", [("name", Value::from("Work"))]))
        .unwrap()
        .ids[0];
    let e = now(personal.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(shared.id(), p))),
            ("area", Value::from(Reference::new(personal.id(), a))),
            ("note", Value::from("filed")),
        ],
    ))
    .unwrap()
    .ids[0];
    (p, a, e)
}

#[test]
fn an_edge_end_is_listed_and_follow_replaces_the_edge_with_its_fields_copied() {
    let db = open();
    let (personal, shared, other) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let (p, a, e) = filing(&personal, &shared);
    moved(&shared, "projects", p, &other);
    let list = stale(&personal);
    assert_eq!(
        listed(&list),
        vec![entry("projectAreas", e, "project", other.id(), p)]
    );

    let written = now(personal.references().follow(&list)).unwrap();

    let ends = [
        ("project", Value::from(Reference::new(other.id(), p))),
        ("area", Value::from(Reference::new(personal.id(), a))),
    ];
    // The edge of the new ends is the one a create of that pair finds.
    let again = now(personal.create("projectAreas", ends)).unwrap();
    assert_eq!(written.ids, again.ids);
    assert_ne!(written.ids[0], e);
    let edge = read(&personal, "projectAreas", written.ids[0]);
    assert_eq!(edge.get::<&str>("note").unwrap(), Some("filed"));
    assert!(read(&personal, "projectAreas", e).deleted());
    assert!(stale(&personal).is_empty());
}

#[test]
fn an_edge_with_both_ends_listed_is_replaced_once() {
    let db = open();
    let (personal, shared, other) = (
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
        now(db.spaces().create()).unwrap(),
    );
    let p = project(&shared);
    let a = now(shared.create("areas", [("name", Value::from("Work"))]))
        .unwrap()
        .ids[0];
    let e = now(personal.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(shared.id(), p))),
            ("area", Value::from(Reference::new(shared.id(), a))),
        ],
    ))
    .unwrap()
    .ids[0];
    now(shared.move_objects(
        &[read(&shared, "projects", p), read(&shared, "areas", a)],
        &other,
    ))
    .unwrap();
    assert_eq!(stale(&personal).len(), 2);

    let written = now(personal.references().follow(&stale(&personal))).unwrap();

    assert_eq!(written.ids.len(), 1);
    let edge = read(&personal, "projectAreas", written.ids[0]);
    assert_eq!(
        edge.get::<Reference>("area").unwrap(),
        Some(Reference::new(other.id(), a))
    );
    assert!(read(&personal, "projectAreas", e).deleted());
}
