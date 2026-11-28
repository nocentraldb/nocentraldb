//! Two devices that create one edge at once (RFC 0018, R1, "Unique per
//! pair"; NOC-569): offline from each other, each creates the edge of one
//! project and one area, with a note of its own. Both derive one id, so
//! the relay carries two creates of one object, which RFC 0004 makes one
//! object; after sync each copy holds one edge, its notes merged as a
//! basic value, the same on both.

use super::support::*;
use crate::members::{AddMember, Role};
use crate::value::{Reference, Value};

const A: Who = 1;
const B: Who = 2;

#[tokio::test(flavor = "multi_thread")]
async fn two_devices_that_create_one_edge_at_once_hold_one_edge() {
    let relay = LocalRelay::start().await;
    let a = open(A, &relay.url()).await;
    let b = open(B, &relay.url()).await;

    let space = now(a.spaces().create()).unwrap();
    let made = |collection: &str| {
        let id = now(space.create(collection, [("name", Value::from("n"))]))
            .unwrap()
            .ids[0];
        (id, Value::from(Reference::new(space.id(), id)))
    };
    let (_, project) = made("projects");
    let (area_id, area) = made("areas");
    let invitation = now(b.invitation());
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&invitation, writer)).unwrap();
    synced(&a).await;
    let mut on_b = Err(());
    eventually("B holds the space", || {
        on_b = now(b.spaces().get(space.id())).map_err(|_| ());
        on_b.is_ok()
    })
    .await;
    let on_b = on_b.unwrap();
    eventually("B holds both ends", || {
        now(on_b.get("areas", area_id)).unwrap().is_some()
    })
    .await;

    relay.proxy.cut();
    let edge = |note: &str| {
        [
            ("project", project.clone()),
            ("area", area.clone()),
            ("note", Value::from(note)),
        ]
    };
    let on_a = now(space.create("projectAreas", edge("A's"))).unwrap().ids;
    let from_b = now(on_b.create("projectAreas", edge("B's"))).unwrap().ids;
    assert_eq!(on_a, from_b, "one pair, one id");
    relay.proxy.restore();
    synced(&a).await;
    synced(&b).await;

    let note = |s: &crate::space::Space| {
        now(s.get("projectAreas", on_a[0]))
            .unwrap()
            .and_then(|edge| edge.get::<&str>("note").unwrap().map(str::to_owned))
    };
    eventually("both read the same note", || {
        let (x, y) = (note(&space), note(&on_b));
        x.is_some() && x == y
    })
    .await;
    for db in [&a, &b] {
        let query = db
            .index("projectAreas", "byProject")
            .unwrap()
            .where_eq([project.clone()]);
        assert_eq!(now(db.find(&query)).unwrap().items.len(), 1, "one edge");
    }
}
