//! A node the field's vocabulary declares, written as its tag through the
//! bridge, the TypeScript SDK's path (RFC 0013, "The first content" and
//! "Parts outside the vocabulary"; NOC-902, NOC-903): `{"$markdown"}`
//! and `{"$edit"}` write an empty block tag `<name></name>` as that node
//! when the vocabulary of the field in the lock declares the name, and
//! refuse an undeclared name with `invalidValue` and `editNotSupported`.

use ncdb_core::cbor::Value;

use super::fields::{fields, op, opened_with, write};
use super::rich_text::lock;
use super::{Bridge, code, field, map, ok, text};

const RULES: &str = "<ownerRules></ownerRules>";

/// A bridge whose `body` declares `ownerRules`, with a space and one task
/// in it: the space and the task's id.
fn with_task() -> (Bridge, Value, Value) {
    let body = r#""body": { "rule": 1, "since": 3, "type": "ncdb/richText" },"#;
    let lock = lock().replacen(
        body,
        r#""body": { "rule": 1, "since": 3, "type": "ncdb/richText", "vocabulary": { "marks": [], "nodes": ["ownerRules", "paragraph"] } },"#,
        1,
    );
    let mut bridge = opened_with(&lock);
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let ids = write(
        &mut bridge,
        &space,
        vec![op("create", "tasks", None, map(&[("title", text("Note"))]))],
    );
    (bridge, space, ids[0].clone())
}

fn update(space: &Value, id: &Value, values: Value) -> Value {
    map(&[
        ("space", space.clone()),
        (
            "ops",
            Value::Array(vec![op("update", "tasks", Some(id), values)]),
        ),
    ])
}

fn markdown(markdown: &str) -> Value {
    map(&[("body", map(&[("$markdown", text(markdown))]))])
}

fn edit(bridge: &mut Bridge, space: &Value, id: &Value, quote: &str, replacement: &str) -> Value {
    let read = ok(
        bridge,
        "richText.read",
        map(&[
            ("space", space.clone()),
            ("collection", text("tasks")),
            ("id", id.clone()),
            ("field", text("body")),
        ]),
    );
    let version = field(&read, "version").expect("a version").clone();
    let edits = Value::Array(vec![map(&[
        ("quote", text(quote)),
        ("replacement", text(replacement)),
    ])]);
    let values = map(&[(
        "body",
        map(&[("$edit", map(&[("version", version), ("edits", edits)]))]),
    )]);
    update(space, id, values)
}

fn body(bridge: &mut Bridge, space: &Value, id: &Value) -> Value {
    field(&fields(bridge, space, "tasks", id), "body")
        .expect("every field")
        .clone()
}

#[test]
fn a_first_document_and_an_edit_write_a_declared_tag_as_its_node() {
    let (mut bridge, space, id) = with_task();
    let first = format!("Intro.\n\n{RULES}\n\nOutro.");
    ok(&mut bridge, "write", update(&space, &id, markdown(&first)));
    assert_eq!(body(&mut bridge, &space, &id), text(&first));
    let moved = edit(
        &mut bridge,
        &space,
        &id,
        &first,
        &format!("Intro.\n\nOutro.\n\n{RULES}"),
    );
    ok(&mut bridge, "write", moved);
    assert_eq!(
        body(&mut bridge, &space, &id),
        text(&format!("Intro.\n\nOutro.\n\n{RULES}"))
    );
    let dropped = edit(
        &mut bridge,
        &space,
        &id,
        &format!("Outro.\n\n{RULES}"),
        "Outro.",
    );
    ok(&mut bridge, "write", dropped);
    assert_eq!(body(&mut bridge, &space, &id), text("Intro.\n\nOutro."));
}

#[test]
fn an_undeclared_tag_answers_its_code() {
    let (mut bridge, space, id) = with_task();
    assert_eq!(
        code(
            &mut bridge,
            "write",
            update(&space, &id, markdown("<callout></callout>"))
        ),
        "invalidValue"
    );
    ok(
        &mut bridge,
        "write",
        update(&space, &id, markdown("Intro.")),
    );
    let added = edit(
        &mut bridge,
        &space,
        &id,
        "Intro.",
        "Intro.\n\n<callout></callout>",
    );
    assert_eq!(code(&mut bridge, "write", added), "editNotSupported");
}
