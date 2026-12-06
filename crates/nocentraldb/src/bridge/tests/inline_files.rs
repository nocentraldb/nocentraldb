//! An inline file through the bridge (RFC 0009, "Field operations per
//! field type", "Get by id"; Carsten, 2026-12-05, NOC-804): the TypeScript
//! SDK writes `{ bytes, name, type }`, the bytes as a byte string, the name
//! and the type optional, `type` "application/octet-stream" when left out;
//! `null` clears it. A read gives `{ name, type, size, bytes }`, with no
//! name when the file has none. Any other form is `invalidValue`, and a
//! file above 256 KiB is `fileTooLarge`.

use ncdb_core::cbor::Value;

use super::fields::{fields, op, opened_with, write};
use super::{Bridge, LOCK, code, field, map, ok, text};

/// The test model with `tasks.preview`, an inline file.
fn lock() -> String {
    let lock = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""preview""#));
    lock
}

fn bytes(len: usize) -> Value {
    Value::Bytes((0..len).map(|i| (i % 251) as u8).collect())
}

/// What `write` answers for a create of a task with `values`.
fn create(bridge: &mut Bridge, space: &Value, values: Value) -> String {
    let written = map(&[
        ("space", space.clone()),
        (
            "ops",
            Value::Array(vec![op("create", "tasks", None, values)]),
        ),
    ]);
    code(bridge, "write", written)
}

#[test]
fn an_inline_file_reads_back_with_its_size_and_null_clears_it() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    let file = map(&[
        ("bytes", bytes(100_000)),
        ("name", text("whiteboard.webp")),
        ("type", text("image/webp")),
    ]);
    let task = write(
        &mut bridge,
        &space,
        vec![op("create", "tasks", None, map(&[("preview", file)]))],
    )
    .remove(0);
    let read = fields(&mut bridge, &space, "tasks", &task);
    assert_eq!(
        field(&read, "preview"),
        Some(&map(&[
            ("bytes", bytes(100_000)),
            ("name", text("whiteboard.webp")),
            ("size", Value::Unsigned(100_000)),
            ("type", text("image/webp")),
        ]))
    );

    // No name and no type: no name, and "application/octet-stream".
    let update = |values| vec![op("update", "tasks", Some(&task), values)];
    write(
        &mut bridge,
        &space,
        update(map(&[("preview", map(&[("bytes", bytes(3))]))])),
    );
    let read = fields(&mut bridge, &space, "tasks", &task);
    assert_eq!(
        field(&read, "preview"),
        Some(&map(&[
            ("bytes", bytes(3)),
            ("size", Value::Unsigned(3)),
            ("type", text("application/octet-stream")),
        ]))
    );

    write(
        &mut bridge,
        &space,
        update(map(&[("preview", Value::Null)])),
    );
    let read = fields(&mut bridge, &space, "tasks", &task);
    let cleared = field(&read, "preview").cloned();
    assert!(matches!(cleared, None | Some(Value::Null)), "{cleared:?}");
}

#[test]
fn another_form_is_refused_and_a_large_file_is_too_large() {
    let mut bridge = opened_with(&lock());
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    for wrong in [
        text("a file"),
        bytes(3),
        map(&[("type", text("image/webp"))]),
        map(&[("bytes", text("abc"))]),
        map(&[("bytes", bytes(3)), ("name", Value::Unsigned(1))]),
        map(&[("bytes", bytes(3)), ("type", Value::Bool(true))]),
        map(&[("bytes", bytes(3)), ("size", Value::Unsigned(3))]),
    ] {
        let values = map(&[("preview", wrong.clone())]);
        assert_eq!(
            create(&mut bridge, &space, values),
            "invalidValue",
            "{wrong:?}"
        );
    }
    let large = map(&[("preview", map(&[("bytes", bytes(262_145))]))]);
    assert_eq!(create(&mut bridge, &space, large), "fileTooLarge");
    let largest = map(&[("preview", map(&[("bytes", bytes(262_144))]))]);
    write(
        &mut bridge,
        &space,
        vec![op("create", "tasks", None, largest)],
    );
}
