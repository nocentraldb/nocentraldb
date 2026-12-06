//! The bridge's causal version (RFC 0009, "The causal version of
//! objects"; NOC-827): `space.version` `{"space": id, "ids": [id]}`
//! answers the version's text, and `space.compare` `{"space": id, "a":
//! text, "b": text}` answers `"before"`, `"after"`, `"equal"`,
//! `"concurrent"` or `"unknown"`. A version of another space, or a text
//! that is no version, fails with `invalidValue`.

use ncdb_core::cbor::Value;

use super::{Bridge, as_text, code, field, map, ok, opened, text};

/// A space with one task: the space id and the task id.
fn task(bridge: &mut Bridge) -> (Value, Value) {
    let space = ok(bridge, "spaces.create", map(&[]));
    let created = write(bridge, &space, "create", None, "first");
    let Some(Value::Array(ids)) = field(&created, "ids") else {
        panic!("{created:?}")
    };
    (space, ids[0].clone())
}

fn write(bridge: &mut Bridge, space: &Value, op: &str, id: Option<&Value>, title: &str) -> Value {
    let mut entries = vec![
        ("op", text(op)),
        ("collection", text("tasks")),
        ("values", map(&[("title", text(title))])),
    ];
    if let Some(id) = id {
        entries.push(("id", id.clone()));
    }
    ok(
        bridge,
        "write",
        map(&[
            ("space", space.clone()),
            ("ops", Value::Array(vec![map(&entries)])),
        ]),
    )
}

fn version(bridge: &mut Bridge, space: &Value, ids: &[&Value]) -> Value {
    ok(
        bridge,
        "space.version",
        map(&[
            ("space", space.clone()),
            (
                "ids",
                Value::Array(ids.iter().map(|id| (*id).clone()).collect()),
            ),
        ]),
    )
}

fn compare(bridge: &mut Bridge, space: &Value, a: &Value, b: &Value) -> String {
    as_text(&ok(
        bridge,
        "space.compare",
        map(&[("space", space.clone()), ("a", a.clone()), ("b", b.clone())]),
    ))
    .to_owned()
}

#[test]
fn a_version_is_its_text_and_compares_before_after_and_equal() {
    let mut bridge = opened();
    let (space, id) = task(&mut bridge);
    let old = version(&mut bridge, &space, &[&id]);
    assert!(as_text(&old).starts_with("v1."));
    assert_eq!(as_text(&old).len(), 67);
    write(&mut bridge, &space, "update", Some(&id), "second");
    let new = version(&mut bridge, &space, &[&id]);
    assert_eq!(compare(&mut bridge, &space, &old, &new), "before");
    assert_eq!(compare(&mut bridge, &space, &new, &old), "after");
    assert_eq!(compare(&mut bridge, &space, &new, &new), "equal");
}

#[test]
fn an_unknown_id_gives_the_empty_version_and_a_change_not_held_unknown() {
    let mut bridge = opened();
    let (space, id) = task(&mut bridge);
    let empty = version(&mut bridge, &space, &[&text(&"77".repeat(16))]);
    assert_eq!(as_text(&empty).len(), 25);
    let mine = version(&mut bridge, &space, &[&id]);
    assert_eq!(compare(&mut bridge, &space, &empty, &mine), "before");
    // Its own version's text with the last character of the change id
    // changed: a change id this copy does not hold. The 48 bytes fill
    // whole groups of base64url, so any last character reads back.
    let mine_text = as_text(&mine);
    let last = if mine_text.ends_with('A') { "B" } else { "A" };
    let ahead = text(&format!("{}{last}", &mine_text[..mine_text.len() - 1]));
    assert_eq!(compare(&mut bridge, &space, &mine, &ahead), "unknown");
}

#[test]
fn a_version_of_another_space_or_no_version_fails_with_invalid_value() {
    let mut bridge = opened();
    let (space, id) = task(&mut bridge);
    let other = ok(&mut bridge, "spaces.create", map(&[]));
    let theirs = version(&mut bridge, &other, &[&id]);
    let mine = version(&mut bridge, &space, &[&id]);
    let args =
        |a: &Value, b: &Value| map(&[("space", space.clone()), ("a", a.clone()), ("b", b.clone())]);
    assert_eq!(
        code(&mut bridge, "space.compare", args(&mine, &theirs)),
        "invalidValue"
    );
    assert_eq!(
        code(&mut bridge, "space.compare", args(&text("v1.x"), &mine)),
        "invalidValue"
    );
    assert_eq!(
        code(&mut bridge, "space.compare", args(&mine, &Value::Null)),
        "invalidValue"
    );
    let no_ids = map(&[("space", space.clone()), ("ids", text("not a list"))]);
    assert_eq!(code(&mut bridge, "space.version", no_ids), "invalidValue");
}
