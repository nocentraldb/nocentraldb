//! An edge copied into an ad-hoc space (RFC 0018, "Unique per pair";
//! Carsten, 2026-11-29, NOC-622 Q4 A): the copy gets the id its ends in
//! the ad-hoc space derive, so a later create of the same pair there finds
//! it. Each end names its target's copy when the target was copied too,
//! and the source otherwise (NOC-649 Q1 A).

mod support;

use nocentraldb::{AdHoc, AdHocCreated, Db, Object, ObjectId, Reference, Space, Value};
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

fn copy(db: &Db, objects: Vec<Object>) -> AdHocCreated {
    let options = AdHoc {
        copy: objects,
        ..AdHoc::default()
    };
    now(db.spaces().create_ad_hoc(options)).unwrap()
}

/// A project, an area and the edge between them, all in a space of `db`,
/// with the note "filed".
fn filed(db: &Db) -> (Space, ObjectId, ObjectId, ObjectId) {
    let space = now(db.spaces().create()).unwrap();
    let named = |collection: &str| {
        now(space.create(collection, [("name", Value::from("n"))]))
            .unwrap()
            .ids[0]
    };
    let (p, a) = (named("projects"), named("areas"));
    let e = now(space.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(space.id(), p))),
            ("area", Value::from(Reference::new(space.id(), a))),
            ("note", Value::from("filed")),
        ],
    ))
    .unwrap()
    .ids[0];
    (space, p, a, e)
}

#[test]
fn an_edge_copied_with_both_ends_names_the_copies_and_gets_the_id_they_derive() {
    let db = open();
    let (space, p, a, e) = filed(&db);

    let created = copy(
        &db,
        vec![
            read(&space, "projects", p),
            read(&space, "areas", a),
            read(&space, "projectAreas", e),
        ],
    );

    let ad_hoc = created.space.id();
    let copy_of = |source| {
        created
            .copies
            .iter()
            .find(|(s, _)| *s == source)
            .map(|(_, copy)| *copy)
            .unwrap()
    };
    let ends = [
        Reference::new(ad_hoc, copy_of(p)),
        Reference::new(ad_hoc, copy_of(a)),
    ];
    assert_eq!(copy_of(e), derived("projectAreas", ends));
    assert_eq!(created.cleared_links, 0, "no end is cleared");
    let edge = read(&created.space, "projectAreas", copy_of(e));
    assert_eq!(edge.get::<Reference>("project").unwrap(), Some(ends[0]));
    assert_eq!(edge.get::<Reference>("area").unwrap(), Some(ends[1]));
    assert_eq!(edge.get::<&str>("note").unwrap(), Some("filed"));
    let again = now(created.space.create(
        "projectAreas",
        [
            ("project", Value::from(ends[0])),
            ("area", Value::from(ends[1])),
        ],
    ))
    .unwrap();
    assert_eq!(again.ids, vec![copy_of(e)], "the create finds the copy");
}

#[test]
fn an_edge_copied_without_its_ends_names_the_sources_and_gets_the_id_they_derive() {
    let db = open();
    let (space, p, a, e) = filed(&db);

    let created = copy(&db, vec![read(&space, "projectAreas", e)]);

    let ends = [Reference::new(space.id(), p), Reference::new(space.id(), a)];
    let (_, id) = created.copies[0];
    assert_eq!(id, derived("projectAreas", ends));
    assert_eq!(created.cleared_links, 0, "no end is cleared");
    let edge = read(&created.space, "projectAreas", id);
    assert_eq!(edge.get::<Reference>("project").unwrap(), Some(ends[0]));
    assert_eq!(edge.get::<Reference>("area").unwrap(), Some(ends[1]));
    assert_eq!(
        now(created.space.source_of(id)).unwrap(),
        Some((space.id(), e)),
        "the parent finds the source"
    );
}

#[test]
fn two_edges_whose_copies_would_be_one_edge_are_refused_and_create_nothing() {
    let db = open();
    let (space, p, a, _) = filed(&db);
    // The same pair in two spaces is two edges (RFC 0018, "Unique per pair").
    let elsewhere = now(db.spaces().create()).unwrap();
    let ends = [
        ("project", Value::from(Reference::new(space.id(), p))),
        ("area", Value::from(Reference::new(space.id(), a))),
    ];
    let first = now(elsewhere.create("projectAreas", ends.clone()))
        .unwrap()
        .ids[0];
    let third = now(db.spaces().create()).unwrap();
    let second = now(third.create("projectAreas", ends)).unwrap().ids[0];
    let spaces = now(db.spaces().list()).unwrap().len();

    let refused = now(db.spaces().create_ad_hoc(AdHoc {
        copy: vec![
            read(&elsewhere, "projectAreas", first),
            read(&third, "projectAreas", second),
        ],
        ..AdHoc::default()
    }))
    .unwrap_err();

    assert_eq!(refused.code(), nocentraldb::ErrorCode::InvalidValue);
    assert_eq!(now(db.spaces().list()).unwrap().len(), spaces);
}

#[test]
fn an_edge_copied_with_one_end_names_that_ends_copy_and_the_other_ends_source() {
    let db = open();
    let (space, p, a, e) = filed(&db);

    let created = copy(
        &db,
        vec![read(&space, "projects", p), read(&space, "projectAreas", e)],
    );

    let (_, project) = created.copies[0];
    let (_, id) = created.copies[1];
    let ends = [
        Reference::new(created.space.id(), project),
        Reference::new(space.id(), a),
    ];
    assert_eq!(id, derived("projectAreas", ends));
    assert_eq!(created.cleared_links, 0, "no end is cleared");
    let edge = read(&created.space, "projectAreas", id);
    assert_eq!(edge.get::<Reference>("project").unwrap(), Some(ends[0]));
    assert_eq!(edge.get::<Reference>("area").unwrap(), Some(ends[1]));
}
