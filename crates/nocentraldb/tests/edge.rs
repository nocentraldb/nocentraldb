//! An edge collection in the Rust SDK (RFC 0018, R1, "Unique per pair" and
//! "An end that is deleted or missing"): a create derives the edge's id
//! from its ends, so creating it again finds the same object and restores
//! it when the copy holds it deleted; an update of an end is refused with
//! `NotAllowed`; each end's index finds every edge of the end, whatever the
//! end's state; and nothing deletes an edge when an end is deleted.

mod support;

use nocentraldb::{ErrorCode, ObjectId, Reference, SpaceId, Value};
use sha2::{Digest, Sha256};
use support::{now, open};

/// The id the RFC derives: the first 16 bytes of SHA-256 of
/// `"nocentraldb/edge"`, the collection's name, and each end's space id
/// and object id, in the order of `edge` in the lock.
fn derived(collection: &str, ends: [Reference; 2]) -> ObjectId {
    let mut hash = Sha256::new();
    hash.update(b"nocentraldb/edge");
    hash.update(collection.as_bytes());
    for end in ends {
        hash.update(bytes(&end.space.to_string()));
        hash.update(bytes(&end.id.to_string()));
    }
    let digest = hash.finalize();
    hex(&digest[..16]).parse().unwrap()
}

/// The bytes of an id's 32 hex digits.
fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn created(space: &nocentraldb::Space, collection: &str, name: &str) -> ObjectId {
    now(space.create(collection, [("name", Value::from(name))]))
        .unwrap()
        .ids[0]
}

fn edge(project: Reference, area: Reference) -> [(&'static str, Value); 2] {
    [
        ("project", Value::from(project)),
        ("area", Value::from(area)),
    ]
}

#[test]
fn a_create_derives_the_edges_id_from_its_ends() {
    let db = open();
    let shared = now(db.spaces().create()).unwrap();
    let personal = now(db.spaces().create()).unwrap();
    let project = Reference::new(shared.id(), created(&shared, "projects", "p"));
    let area = Reference::new(personal.id(), created(&personal, "areas", "a"));
    let written = now(personal.create("projectAreas", edge(project, area))).unwrap();
    assert_eq!(written.ids, vec![derived("projectAreas", [project, area])]);
}

#[test]
fn a_bare_object_id_names_the_edges_own_space_in_the_id_too() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project = created(&space, "projects", "p");
    let area = created(&space, "areas", "a");
    let written = now(space.create(
        "projectAreas",
        [
            ("project", Value::from(project)),
            ("area", Value::from(area)),
        ],
    ))
    .unwrap();
    assert_eq!(
        written.ids,
        vec![derived(
            "projectAreas",
            [
                Reference::new(space.id(), project),
                Reference::new(space.id(), area)
            ]
        )]
    );
}

#[test]
fn creating_an_edge_again_finds_the_same_object_and_writes_its_fields() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project = Reference::new(space.id(), created(&space, "projects", "p"));
    let area = Reference::new(space.id(), created(&space, "areas", "a"));
    let first = now(space.write(|tx| {
        let [p, a] = edge(project, area);
        tx.create("projectAreas", [p, a, ("note", Value::from("first"))])
            .map(|_| ())
    }))
    .unwrap();
    let again = now(space.write(|tx| {
        let [p, a] = edge(project, area);
        tx.create("projectAreas", [p, a, ("note", Value::from("again"))])
            .map(|_| ())
    }))
    .unwrap();
    assert_eq!(first.ids, again.ids);
    let read = now(space.get("projectAreas", again.ids[0]))
        .unwrap()
        .unwrap();
    assert_eq!(read.get::<&str>("note").unwrap(), Some("again"));
    let query = db
        .index("projectAreas", "byArea")
        .unwrap()
        .where_eq([Value::from(area)]);
    assert_eq!(now(db.find(&query)).unwrap().items.len(), 1, "one edge");
}

#[test]
fn creating_a_deleted_edge_again_restores_it() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project = Reference::new(space.id(), created(&space, "projects", "p"));
    let area = Reference::new(space.id(), created(&space, "areas", "a"));
    let id = now(space.create("projectAreas", edge(project, area)))
        .unwrap()
        .ids[0];
    now(space.delete("projectAreas", id)).unwrap();
    assert!(
        now(space.get("projectAreas", id))
            .unwrap()
            .unwrap()
            .deleted()
    );
    let again = now(space.create("projectAreas", edge(project, area))).unwrap();
    assert_eq!(again.ids, vec![id]);
    assert!(
        !now(space.get("projectAreas", id))
            .unwrap()
            .unwrap()
            .deleted()
    );
}

#[test]
fn the_same_pair_in_two_spaces_is_two_edges() {
    let db = open();
    let shared = now(db.spaces().create()).unwrap();
    let project = Reference::new(shared.id(), created(&shared, "projects", "p"));
    let area = Reference::new(shared.id(), created(&shared, "areas", "a"));
    let other = now(db.spaces().create()).unwrap();
    let here = now(shared.create("projectAreas", edge(project, area))).unwrap();
    let there = now(other.create("projectAreas", edge(project, area))).unwrap();
    // One id, but an object id is unique only in its space (RFC 0002).
    assert_eq!(here.ids, there.ids);
    assert!(
        now(shared.get("projectAreas", here.ids[0]))
            .unwrap()
            .is_some()
    );
    assert!(
        now(other.get("projectAreas", there.ids[0]))
            .unwrap()
            .is_some()
    );
}

#[test]
fn an_update_of_an_end_is_refused_with_not_allowed() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project = Reference::new(space.id(), created(&space, "projects", "p"));
    let area = Reference::new(space.id(), created(&space, "areas", "a"));
    let other = Reference::new(space.id(), created(&space, "areas", "b"));
    let id = now(space.create("projectAreas", edge(project, area)))
        .unwrap()
        .ids[0];
    let error = now(space.update("projectAreas", id, [("area", Value::from(other))])).unwrap_err();
    assert_eq!(error.code(), ErrorCode::NotAllowed);
    assert!(error.to_string().contains("area"), "{error}");
    // A field that is no end is written as on any object.
    now(space.update("projectAreas", id, [("note", Value::from("n"))])).unwrap();
}

#[test]
fn a_create_that_lacks_an_end_is_refused_with_invalid_value() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project = Reference::new(space.id(), created(&space, "projects", "p"));
    let error = now(space.create(
        "projectAreas",
        [
            ("project", Value::from(project)),
            ("note", Value::from("n")),
        ],
    ))
    .unwrap_err();
    assert_eq!(error.code(), ErrorCode::InvalidValue);
    assert!(error.to_string().contains("area"), "{error}");
}

#[test]
fn the_end_index_finds_every_edge_of_an_end() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project = Reference::new(space.id(), created(&space, "projects", "p"));
    let areas: Vec<Reference> = ["a", "b", "c"]
        .iter()
        .map(|name| Reference::new(space.id(), created(&space, "areas", name)))
        .collect();
    for area in &areas {
        now(space.create("projectAreas", edge(project, *area))).unwrap();
    }
    let query = db
        .index("projectAreas", "byProject")
        .unwrap()
        .where_eq([Value::from(project)]);
    assert_eq!(now(db.find(&query)).unwrap().items.len(), 3);
}

#[test]
fn an_edge_stays_and_stays_in_its_end_index_when_an_end_is_deleted() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let project_id = created(&space, "projects", "p");
    let project = Reference::new(space.id(), project_id);
    let area = Reference::new(space.id(), created(&space, "areas", "a"));
    let id = now(space.create("projectAreas", edge(project, area)))
        .unwrap()
        .ids[0];
    now(space.delete("projects", project_id)).unwrap();
    let read = now(space.get("projectAreas", id)).unwrap().unwrap();
    assert!(!read.deleted(), "nothing deletes the edge");
    assert_eq!(read.get::<Reference>("project").unwrap(), Some(project));
    let query = db
        .index("projectAreas", "byProject")
        .unwrap()
        .where_eq([Value::from(project)]);
    let found: Vec<ObjectId> = now(db.find(&query))
        .unwrap()
        .items
        .iter()
        .map(|item| item.id())
        .collect();
    assert_eq!(found, vec![id]);
}

#[test]
fn an_edge_to_an_end_this_member_does_not_hold_is_written_and_found() {
    // A missing end: the target is in a space this member never held.
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let elsewhere = Reference::new(
        "09090909090909090909090909090909"
            .parse::<SpaceId>()
            .unwrap(),
        "08080808080808080808080808080808"
            .parse::<ObjectId>()
            .unwrap(),
    );
    let area = Reference::new(space.id(), created(&space, "areas", "a"));
    let written = now(space.create("projectAreas", edge(elsewhere, area))).unwrap();
    assert_eq!(
        written.ids,
        vec![derived("projectAreas", [elsewhere, area])]
    );
    let query = db
        .index("projectAreas", "byProject")
        .unwrap()
        .where_eq([Value::from(elsewhere)]);
    assert_eq!(now(db.find(&query)).unwrap().items.len(), 1);
}
