//! An edge that moves with its ends (RFC 0018, "An end that moves";
//! Carsten, 2026-11-29, NOC-622 Q1 A): the move writes each end among the
//! moved objects with the new space, so the new space gets the edge under
//! the id its new ends derive, and a later create of the same pair there
//! finds it. The trace in the old space keeps the old id. An edge whose
//! ends the move leaves as they are keeps its id.

mod support;

use nocentraldb::{Object, ObjectId, Reference, Space, Value};
use sha2::{Digest, Sha256};
use support::{now, open};

/// The id the RFC derives (RFC 0018, "Unique per pair").
fn derived(collection: &str, ends: [Reference; 2]) -> ObjectId {
    let mut hash = Sha256::new();
    hash.update(b"nocentraldb/edge");
    hash.update(collection.as_bytes());
    for end in ends {
        for id in [end.space.to_string(), end.id.to_string()] {
            let bytes: Vec<u8> = (0..id.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&id[i..i + 2], 16).unwrap())
                .collect();
            hash.update(bytes);
        }
    }
    let digest = hash.finalize();
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    hex.parse().unwrap()
}

fn read(space: &Space, collection: &str, id: ObjectId) -> Object {
    now(space.get(collection, id)).unwrap().unwrap()
}

fn created(space: &Space, collection: &str) -> ObjectId {
    now(space.create(collection, [("name", Value::from("n"))]))
        .unwrap()
        .ids[0]
}

/// A project, an area and the edge between them, all in `space`, with the
/// note "filed".
fn filed(space: &Space) -> (ObjectId, ObjectId, ObjectId) {
    let project = created(space, "projects");
    let area = created(space, "areas");
    let edge = now(space.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(space.id(), project))),
            ("area", Value::from(Reference::new(space.id(), area))),
            ("note", Value::from("filed")),
        ],
    ))
    .unwrap()
    .ids[0];
    (project, area, edge)
}

#[test]
fn an_edge_moved_with_its_ends_gets_the_id_its_new_ends_derive() {
    let db = open();
    let old = now(db.spaces().create()).unwrap();
    let new = now(db.spaces().create()).unwrap();
    let (p, a, e) = filed(&old);

    let moved = now(old.move_objects(
        &[
            read(&old, "projects", p),
            read(&old, "areas", a),
            read(&old, "projectAreas", e),
        ],
        &new,
    ))
    .unwrap();

    let ends = [Reference::new(new.id(), p), Reference::new(new.id(), a)];
    let id = derived("projectAreas", ends);
    assert_ne!(id, e);
    assert_eq!(moved.ids, vec![p, a, id], "the ids in the new space");
    let edge = read(&new, "projectAreas", id);
    assert_eq!(edge.get::<Reference>("project").unwrap(), Some(ends[0]));
    assert_eq!(edge.get::<Reference>("area").unwrap(), Some(ends[1]));
    assert_eq!(edge.get::<&str>("note").unwrap(), Some("filed"));
    assert!(now(new.get("projectAreas", e)).unwrap().is_none());
    // The trace in the old space keeps the old id.
    assert_eq!(read(&old, "projectAreas", e).moved_to(), Some(new.id()));
}

#[test]
fn a_create_of_the_same_pair_in_the_new_space_finds_the_moved_edge() {
    let db = open();
    let old = now(db.spaces().create()).unwrap();
    let new = now(db.spaces().create()).unwrap();
    let (p, a, e) = filed(&old);
    let moved = now(old.move_objects(
        &[
            read(&old, "projects", p),
            read(&old, "areas", a),
            read(&old, "projectAreas", e),
        ],
        &new,
    ))
    .unwrap();

    let again = now(new.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(new.id(), p))),
            ("area", Value::from(Reference::new(new.id(), a))),
        ],
    ))
    .unwrap();

    assert_eq!(again.ids, vec![moved.ids[2]]);
    let query = db
        .index("projectAreas", "byArea")
        .unwrap()
        .where_eq([Value::from(Reference::new(new.id(), a))]);
    assert_eq!(now(db.find(&query)).unwrap().items.len(), 1, "one edge");
}

#[test]
fn an_edge_moved_with_one_end_gets_the_id_of_that_end_rewritten() {
    let db = open();
    let old = now(db.spaces().create()).unwrap();
    let new = now(db.spaces().create()).unwrap();
    let (p, a, e) = filed(&old);

    let moved = now(old.move_objects(
        &[read(&old, "projects", p), read(&old, "projectAreas", e)],
        &new,
    ))
    .unwrap();

    let ends = [Reference::new(new.id(), p), Reference::new(old.id(), a)];
    let id = derived("projectAreas", ends);
    assert_eq!(moved.ids, vec![p, id]);
    let edge = read(&new, "projectAreas", id);
    assert_eq!(edge.get::<Reference>("area").unwrap(), Some(ends[1]));
}

#[test]
fn an_edge_moved_without_its_ends_keeps_its_id() {
    let db = open();
    let old = now(db.spaces().create()).unwrap();
    let new = now(db.spaces().create()).unwrap();
    let (p, a, e) = filed(&old);

    let moved = now(old.move_objects(&[read(&old, "projectAreas", e)], &new)).unwrap();

    assert_eq!(moved.ids, vec![e]);
    let edge = read(&new, "projectAreas", e);
    assert_eq!(
        edge.get::<Reference>("project").unwrap(),
        Some(Reference::new(old.id(), p))
    );
    assert_eq!(
        edge.get::<Reference>("area").unwrap(),
        Some(Reference::new(old.id(), a))
    );
}

#[test]
fn an_edge_moved_back_with_its_ends_takes_its_old_id_and_trace_back() {
    let db = open();
    let old = now(db.spaces().create()).unwrap();
    let new = now(db.spaces().create()).unwrap();
    let (p, a, e) = filed(&old);
    let there = now(old.move_objects(
        &[
            read(&old, "projects", p),
            read(&old, "areas", a),
            read(&old, "projectAreas", e),
        ],
        &new,
    ))
    .unwrap();

    let back = now(new.move_objects(
        &[
            read(&new, "projects", p),
            read(&new, "areas", a),
            read(&new, "projectAreas", there.ids[2]),
        ],
        &old,
    ))
    .unwrap();

    assert_eq!(back.ids, vec![p, a, e]);
    let edge = read(&old, "projectAreas", e);
    assert_eq!(edge.moved_to(), None);
    assert_eq!(edge.get::<&str>("note").unwrap(), Some("filed"));
    assert_eq!(
        edge.get::<Reference>("project").unwrap(),
        Some(Reference::new(old.id(), p))
    );
    assert_eq!(
        read(&new, "projectAreas", there.ids[2]).moved_to(),
        Some(old.id())
    );
}
