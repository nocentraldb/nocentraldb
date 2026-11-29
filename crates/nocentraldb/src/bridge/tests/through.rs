//! A page of an index through a reference through the bridge (RFC 0018,
//! "The form"): each item is the referencing object, and `$targets` holds,
//! per reference the index reads through, the target's collection and the
//! target as `get` reads it in its own space, so that the TypeScript SDK
//! reads its fields by their collection's types. A target that does not
//! resolve is not in the page.

use ncdb_core::cbor::Value;

use super::fields::{op, opened_with, write};
use super::{Bridge, field, map, ok, text};
use crate::through_tests::through_lock;

/// A new object of `collection` in `space` named `name`, as the reference
/// to it.
fn made(bridge: &mut Bridge, space: &Value, collection: &str, name: &str) -> Value {
    let id = write(
        bridge,
        space,
        vec![op("create", collection, None, map(&[("name", text(name))]))],
    )
    .remove(0);
    map(&[("space", space.clone()), ("id", id)])
}

#[test]
fn a_page_through_a_reference_carries_each_target_under_targets() {
    let mut bridge = opened_with(&through_lock());
    let team = ok(&mut bridge, "spaces.create", map(&[]));
    let private = ok(&mut bridge, "spaces.create", map(&[]));
    let first = made(&mut bridge, &team, "projects", "b");
    let second = made(&mut bridge, &team, "projects", "a");
    let area = made(&mut bridge, &private, "areas", "home");
    for project in [&first, &second] {
        write(
            &mut bridge,
            &private,
            vec![op(
                "create",
                "projectAreas",
                None,
                map(&[("project", project.clone()), ("area", area.clone())]),
            )],
        );
    }
    let query = map(&[
        ("collection", text("projectAreas")),
        ("index", text("byProjectName")),
        ("equal", Value::Array(vec![area.clone()])),
    ]);
    let page = ok(&mut bridge, "find", map(&[("query", query)]));
    let Some(Value::Array(items)) = field(&page, "items") else {
        panic!("{page:?}")
    };
    let names: Vec<Value> = items
        .iter()
        .map(|item| {
            let targets = field(item, "$targets").expect("the item's targets");
            let target = field(targets, "project").expect("its project");
            assert_eq!(field(target, "collection"), Some(&text("projects")));
            let project = field(target, "object").expect("the project as get reads it");
            assert_eq!(field(project, "$space"), field(&first, "space"));
            field(field(project, "fields").expect("its fields"), "name")
                .expect("the project's name")
                .clone()
        })
        .collect();
    assert_eq!(names, vec![text("a"), text("b")]);
}
