//! An agent's anchored edits through the bridge (RFC 0013, "An agent:
//! anchored edits"; NOC-464): `richText.read` answers the field's Markdown
//! and its version as 32 hex digits, and a write of `{"$edit": {"version":
//! text, "edits": [...]}}` makes the edits as `RichTextEdit` does, each
//! `{"quote", "replacement"}`, `{"after", "insert"}` or `{"append"}`, with
//! the anchored-edit error codes in RFC 0009's case.

use ncdb_core::cbor::Value;

use super::fields::{fields, op, write};
use super::rich_text::with_task;
use super::{Bridge, as_text, code, field, map, ok, text};

fn read(bridge: &mut Bridge, space: &Value, id: &Value) -> Value {
    ok(
        bridge,
        "richText.read",
        map(&[
            ("space", space.clone()),
            ("collection", text("tasks")),
            ("id", id.clone()),
            ("field", text("body")),
        ]),
    )
}

fn version(read: &Value) -> Value {
    field(read, "version").expect("a version").clone()
}

fn edit(version: &Value, edits: Vec<Value>) -> Value {
    map(&[(
        "$edit",
        map(&[("version", version.clone()), ("edits", Value::Array(edits))]),
    )])
}

fn replace(quote: &str, replacement: &str) -> Value {
    map(&[("quote", text(quote)), ("replacement", text(replacement))])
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

fn body(bridge: &mut Bridge, space: &Value, id: &Value) -> Value {
    field(&fields(bridge, space, "tasks", id), "body")
        .expect("every field")
        .clone()
}

/// A task whose body holds `markdown`.
fn task_with(markdown: &str) -> (Bridge, Value, Value) {
    let (mut bridge, space, id) = with_task();
    write(
        &mut bridge,
        &space,
        vec![op(
            "update",
            "tasks",
            Some(&id),
            map(&[("body", map(&[("$markdown", text(markdown))]))]),
        )],
    );
    (bridge, space, id)
}

#[test]
fn a_read_answers_the_markdown_and_a_version_of_32_hex_digits() {
    let (mut bridge, space, id) = task_with("We ship on **Friday**.");
    let read = read(&mut bridge, &space, &id);
    assert_eq!(
        field(&read, "markdown"),
        Some(&text("We ship on **Friday**."))
    );
    let version = as_text(&version(&read)).to_owned();
    assert_eq!(version.len(), 32);
    assert!(version.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn an_edit_replaces_inserts_after_and_appends_in_order() {
    let (mut bridge, space, id) = task_with("- one\n- two\n\nWe ship on Friday.");
    let at = version(&read(&mut bridge, &space, &id));
    write(
        &mut bridge,
        &space,
        vec![op(
            "update",
            "tasks",
            Some(&id),
            map(&[(
                "body",
                edit(
                    &at,
                    vec![
                        replace("Friday", "Monday"),
                        map(&[("after", text("one")), ("insert", text("Added."))]),
                        map(&[("append", text("Last."))]),
                    ],
                ),
            )]),
        )],
    );
    assert_eq!(
        body(&mut bridge, &space, &id),
        text("- one\n- two\n\nAdded.\n\nWe ship on Monday.\n\nLast.")
    );
}

#[test]
fn a_mention_in_the_middle_of_a_run_of_text_splits_it_when_the_rewritten_side_is_quoted() {
    // Carsten, 2026-11-30, NOC-614, Q3 B: split only when the side
    // rewritten lies inside the quote; refused otherwise.
    let mention = "[@](ncdb:0123456789abcdef0123456789abcdef/fedcba9876543210fedcba9876543210)";
    let (mut bridge, space, id) = task_with("Ask about it.");
    let at = version(&read(&mut bridge, &space, &id));
    let refused = edit(&at, vec![replace("about", &format!("{mention} about"))]);
    assert_eq!(
        code(
            &mut bridge,
            "write",
            update(&space, &id, map(&[("body", refused)]))
        ),
        "editNotSupported"
    );
    let split = edit(
        &at,
        vec![replace("Ask about", &format!("Ask {mention} about"))],
    );
    ok(
        &mut bridge,
        "write",
        update(&space, &id, map(&[("body", split)])),
    );
    assert_eq!(
        body(&mut bridge, &space, &id),
        text(&format!("Ask {mention} about it."))
    );
}

#[test]
fn each_refusal_answers_its_code() {
    let (mut bridge, space, id) = task_with("Ship it.\n\nShip it. On **Friday**.");
    let at = version(&read(&mut bridge, &space, &id));
    for (edits, expected) in [
        (vec![replace("Saturday", "Sunday")], "anchorNotFound"),
        (vec![replace("Ship it.", "Done.")], "anchorAmbiguous"),
        (vec![replace("On **Fri", "On **Mon")], "anchorInsideMarkup"),
        (vec![replace("Friday", "<b>Monday</b>")], "editNotSupported"),
    ] {
        let values = map(&[("body", edit(&at, edits))]);
        assert_eq!(
            code(&mut bridge, "write", update(&space, &id, values)),
            expected
        );
    }
    let unknown = text("00112233445566778899aabbccddeeff");
    let values = map(&[("body", edit(&unknown, vec![replace("Friday", "Monday")]))]);
    assert_eq!(
        code(&mut bridge, "write", update(&space, &id, values)),
        "versionExpired"
    );
}

#[test]
fn a_malformed_edit_is_invalid_value() {
    let (mut bridge, space, id) = task_with("Plan.");
    let at = version(&read(&mut bridge, &space, &id));
    for edits in [
        vec![map(&[("quote", text("Plan."))])],
        vec![map(&[("insert", text("A."))])],
        vec![text("Plan.")],
    ] {
        let values = map(&[("body", edit(&at, edits))]);
        assert_eq!(
            code(&mut bridge, "write", update(&space, &id, values)),
            "invalidValue"
        );
    }
    let values = map(&[(
        "body",
        edit(&text("not hex"), vec![replace("Plan.", "Done.")]),
    )]);
    assert_eq!(
        code(&mut bridge, "write", update(&space, &id, values)),
        "invalidValue"
    );
}
