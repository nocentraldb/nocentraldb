//! An edge whose end moves, across two members (RFC 0018, "An end that
//! moves"; Carsten, 2026-11-29, NOC-622 Q1 A, Q2 A).
//!
//! - A moves a project, an area and the edge between them into a space B
//!   holds: B receives the edge under the id its new ends derive, so B's
//!   create of the same pair writes that edge again, not a second one.
//! - A's private filing of a shared project, an edge in a space both hold,
//!   names the project in a space B does not hold. After the project moves
//!   into a space B holds, B reads no trace and lists nothing to follow; A
//!   follows the end, and B receives the replacement: the old edge
//!   deleted, the edge of the new ends with its note, the same on both.

use super::support::*;
use crate::members::{AddMember, Role};
use crate::space::Space;
use crate::value::{Reference, Value};

const A: Who = 1;
const B: Who = 2;

fn writer() -> AddMember {
    AddMember {
        role: Role::Writer,
        fingerprint: None,
    }
}

/// Adds B to A's space `space` and waits until B holds it.
async fn shared_with(space: &Space, a: &crate::Db, b: &crate::Db) -> Space {
    now(space.members().add(&now(b.invitation()), writer())).unwrap();
    synced(a).await;
    let mut on_b = Err(());
    eventually("B holds the space", || {
        on_b = now(b.spaces().get(space.id())).map_err(|_| ());
        on_b.is_ok()
    })
    .await;
    on_b.unwrap()
}

fn named(space: &Space, collection: &str) -> crate::ObjectId {
    now(space.create(collection, [("name", Value::from("n"))]))
        .unwrap()
        .ids[0]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_of_the_new_space_receives_a_moved_edge_under_the_id_its_ends_derive() {
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;
    let old = now(a.spaces().create()).unwrap();
    let new = now(a.spaces().create()).unwrap();
    let on_b = shared_with(&new, &a, &b).await;
    let (p, ar) = (named(&old, "projects"), named(&old, "areas"));
    let e = now(old.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(old.id(), p))),
            ("area", Value::from(Reference::new(old.id(), ar))),
            ("note", Value::from("filed")),
        ],
    ))
    .unwrap()
    .ids[0];
    let read = |collection: &str, id| now(old.get(collection, id)).unwrap().unwrap();
    let objects = [
        read("projects", p),
        read("areas", ar),
        read("projectAreas", e),
    ];
    let moved = now(old.move_objects(&objects, &new)).unwrap().ids[2];
    synced(&a).await;

    eventually("B holds the moved edge", || {
        now(on_b.get("projectAreas", moved)).unwrap().is_some()
    })
    .await;
    let again = now(on_b.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(new.id(), p))),
            ("area", Value::from(Reference::new(new.id(), ar))),
        ],
    ))
    .unwrap();
    assert_eq!(again.ids, vec![moved], "one pair, one edge");
    let note = now(on_b.get("projectAreas", moved)).unwrap().unwrap();
    assert_eq!(note.get::<&str>("note").unwrap(), Some("filed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_followed_edge_end_replaces_the_edge_on_every_member() {
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;
    let filing = now(a.spaces().create()).unwrap();
    let shared = now(a.spaces().create()).unwrap();
    let other = now(a.spaces().create()).unwrap();
    let filing_on_b = shared_with(&filing, &a, &b).await;
    shared_with(&other, &a, &b).await;
    let p = named(&shared, "projects");
    let ar = named(&filing, "areas");
    let e = now(filing.create(
        "projectAreas",
        [
            ("project", Value::from(Reference::new(shared.id(), p))),
            ("area", Value::from(Reference::new(filing.id(), ar))),
            ("note", Value::from("filed")),
        ],
    ))
    .unwrap()
    .ids[0];
    let project = now(shared.get("projects", p)).unwrap().unwrap();
    now(shared.move_objects(&[project], &other)).unwrap();
    synced(&a).await;
    eventually("B holds the edge", || {
        now(filing_on_b.get("projectAreas", e)).unwrap().is_some()
    })
    .await;
    // B holds no copy of `shared`, so it reads no trace there.
    assert!(
        now(filing_on_b.references().through_traces())
            .unwrap()
            .is_empty()
    );

    let stale = now(filing.references().through_traces()).unwrap();
    let replaced = now(filing.references().follow(&stale)).unwrap().ids[0];
    synced(&a).await;

    eventually("B holds the edge of the new ends", || {
        now(filing_on_b.get("projectAreas", replaced))
            .unwrap()
            .is_some()
    })
    .await;
    for space in [&filing, &filing_on_b] {
        let edge = now(space.get("projectAreas", replaced)).unwrap().unwrap();
        assert_eq!(
            edge.get::<Reference>("project").unwrap(),
            Some(Reference::new(other.id(), p))
        );
        assert_eq!(edge.get::<&str>("note").unwrap(), Some("filed"));
        assert!(
            now(space.get("projectAreas", e))
                .unwrap()
                .unwrap()
                .deleted()
        );
    }
}
