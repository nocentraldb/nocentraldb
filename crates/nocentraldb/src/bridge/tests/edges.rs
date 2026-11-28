//! An edge written through the bridge (RFC 0018, R1, "Unique per pair";
//! NOC-569): the TypeScript SDK sends the create of an edge without an id,
//! and the core derives it from the ends, so a second create gives the
//! same id; an update of an end is refused with `notAllowed`.

use ncdb_core::cbor::Value;

use super::fields::{op, opened_with, write};
use super::{Bridge, LOCK, code, map, ok, text};

/// A new object of `collection` in `space`, as the reference to it.
fn made(bridge: &mut Bridge, space: &Value, collection: &str) -> Value {
    let id = write(
        bridge,
        space,
        vec![op("create", collection, None, map(&[("name", text("n"))]))],
    )
    .remove(0);
    map(&[("space", space.clone()), ("id", id)])
}

#[test]
fn a_create_without_an_id_gives_the_id_of_the_edge_its_ends_name() {
    let mut bridge = opened_with(LOCK);
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let project = made(&mut bridge, &space, "projects");
    let area = made(&mut bridge, &space, "areas");
    let ends = || map(&[("project", project.clone()), ("area", area.clone())]);
    let first = write(
        &mut bridge,
        &space,
        vec![op("create", "projectAreas", None, ends())],
    );
    let again = write(
        &mut bridge,
        &space,
        vec![op("create", "projectAreas", None, ends())],
    );
    assert_eq!(first, again);
    let update = code(
        &mut bridge,
        "write",
        map(&[
            ("space", space.clone()),
            (
                "ops",
                Value::Array(vec![op(
                    "update",
                    "projectAreas",
                    Some(&first[0]),
                    map(&[("area", project.clone())]),
                )]),
            ),
        ]),
    );
    assert_eq!(update, "notAllowed");
}
