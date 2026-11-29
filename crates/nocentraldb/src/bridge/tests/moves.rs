//! Moving objects through the bridge (NOC-476; RFC 0016, "The SDK call and
//! its notice"): `space.move`, the trace a `get` reads, and a write to it.

use ncdb_core::cbor::Value;

use super::{Bridge, as_text, code, field, get_task, map, ok, opened, text, write_one};

/// Creates a task in `space` with `values` and answers its id.
fn task(bridge: &mut Bridge, space: &Value, values: Value) -> Value {
    let written = write_one(
        bridge,
        space,
        map(&[
            ("op", text("create")),
            ("collection", text("tasks")),
            ("values", values),
        ]),
    );
    let Some(Value::Array(ids)) = field(&written, "ids") else {
        panic!("{written:?}")
    };
    ids[0].clone()
}

/// An object as `space.move` takes it.
fn object(space: &Value, id: &Value) -> Value {
    map(&[
        ("space", space.clone()),
        ("collection", text("tasks")),
        ("id", id.clone()),
    ])
}

fn move_args(space: &Value, objects: Vec<Value>, destination: &Value) -> Value {
    map(&[
        ("space", space.clone()),
        ("objects", Value::Array(objects)),
        ("destination", destination.clone()),
    ])
}

#[test]
fn a_move_answers_its_notice_the_ids_the_cleared_links_and_the_conflicts() {
    let mut bridge = opened();
    let old = ok(&mut bridge, "spaces.create", map(&[]));
    let new = ok(&mut bridge, "spaces.create", map(&[]));
    let a = task(&mut bridge, &old, map(&[("title", text("A"))]));
    let b = task(&mut bridge, &old, map(&[("title", text("B"))]));

    let moved = ok(
        &mut bridge,
        "space.move",
        move_args(&old, vec![object(&old, &b), object(&old, &a)], &new),
    );

    let notice = field(&moved, "notice").expect("a notice");
    assert_eq!(field(notice, "code"), Some(&text("objectMoved")));
    assert!(!as_text(field(notice, "text").expect("its text")).is_empty());
    assert_eq!(
        field(&moved, "ids"),
        Some(&Value::Array(vec![b.clone(), a.clone()]))
    );
    assert_eq!(field(&moved, "clearedLinks"), Some(&Value::Unsigned(0)));
    assert_eq!(field(&moved, "conflicts"), Some(&Value::Array(Vec::new())));

    let read = get_task(&mut bridge, &new, as_text(&a));
    assert_eq!(field(&read, "$space"), Some(&new));
    assert_eq!(field(&read, "$moved"), None);
    let fields = field(&read, "fields").expect("its fields");
    assert_eq!(field(fields, "title"), Some(&text("A")));
}

#[test]
fn a_get_of_the_trace_names_the_new_space_and_no_fields() {
    let mut bridge = opened();
    let old = ok(&mut bridge, "spaces.create", map(&[]));
    let new = ok(&mut bridge, "spaces.create", map(&[]));
    let a = task(&mut bridge, &old, map(&[("title", text("A"))]));
    ok(
        &mut bridge,
        "space.move",
        move_args(&old, vec![object(&old, &a)], &new),
    );

    let trace = get_task(&mut bridge, &old, as_text(&a));
    assert_eq!(field(&trace, "$id"), Some(&a));
    let moved = field(&trace, "$moved").expect("$moved");
    assert_eq!(field(moved, "space"), Some(&new));
    let Some(Value::Map(fields)) = field(&trace, "fields") else {
        panic!("{trace:?}")
    };
    assert!(
        fields.values().all(|value| *value == Value::Null),
        "{trace:?}"
    );
}

#[test]
fn a_write_to_the_trace_is_refused_with_moved() {
    let mut bridge = opened();
    let old = ok(&mut bridge, "spaces.create", map(&[]));
    let new = ok(&mut bridge, "spaces.create", map(&[]));
    let a = task(&mut bridge, &old, map(&[("title", text("A"))]));
    ok(
        &mut bridge,
        "space.move",
        move_args(&old, vec![object(&old, &a)], &new),
    );

    let update = map(&[
        ("op", text("update")),
        ("collection", text("tasks")),
        ("id", a.clone()),
        ("values", map(&[("title", text("B"))])),
    ]);
    let refused = code(
        &mut bridge,
        "write",
        map(&[("space", old.clone()), ("ops", Value::Array(vec![update]))]),
    );
    assert_eq!(refused, "moved");
}

#[test]
fn a_move_of_a_trace_or_an_object_of_another_space_is_refused_with_invalid_value() {
    let mut bridge = opened();
    let old = ok(&mut bridge, "spaces.create", map(&[]));
    let new = ok(&mut bridge, "spaces.create", map(&[]));
    let a = task(&mut bridge, &old, map(&[("title", text("A"))]));
    let elsewhere = task(&mut bridge, &new, map(&[("title", text("N"))]));

    let refused = code(
        &mut bridge,
        "space.move",
        move_args(&old, vec![object(&new, &elsewhere)], &new),
    );
    assert_eq!(refused, "invalidValue");

    ok(
        &mut bridge,
        "space.move",
        move_args(&old, vec![object(&old, &a)], &new),
    );
    let refused = code(
        &mut bridge,
        "space.move",
        move_args(&old, vec![object(&old, &a)], &new),
    );
    assert_eq!(refused, "invalidValue");
}
