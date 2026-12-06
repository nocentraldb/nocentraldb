//! An inline file (RFC 0009, "Field operations per field type", "Get by
//! id", "The Rust SDK"; RFC 0022, "The inline file"; Carsten, 2026-12-05,
//! NOC-804): `InlineFile`, at most 256 KiB, written with `Value::from`,
//! read with `get::<InlineFile>`, cleared with `Value::clear()`. A larger
//! file is refused with `FileTooLarge` before anything is written, a field
//! of another type refuses it, and a move carries it to the other space.

mod support;

use nocentraldb::{Db, ErrorCode, InlineFile, ObjectId, OpenOptions, Space, Value};
use support::{LOCK, now};

/// 256 KiB, the largest inline file.
const LIMIT: usize = 262_144;

/// The test model with `tasks.preview`, an inline file, and
/// `projects.photo`, a personal inline file about the project itself.
fn lock() -> String {
    let lock = LOCK
        .replacen(
            r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
            r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "preview": { "inline": true, "rule": 1, "since": 1, "type": "ncdb/file" },"#,
            1,
        )
        .replacen(
            r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" }"#,
            r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" },
        "photo": { "inline": true, "personal": { "person": "self" }, "rule": 1, "since": 1, "type": "ncdb/file" }"#,
            1,
        );
    assert!(lock.contains(r#""preview""#) && lock.contains(r#""photo""#));
    lock
}

fn open() -> Db {
    now(Db::open(OpenOptions::new(&lock()).in_memory())).unwrap()
}

/// `len` bytes that differ from block to block.
fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

fn preview(space: &Space, task: ObjectId) -> Option<InlineFile> {
    now(space.get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<InlineFile>("preview")
        .unwrap()
}

#[test]
fn an_inline_file_holds_at_most_256_kib() {
    let file = InlineFile::new(bytes(LIMIT), "image/webp").unwrap();
    assert_eq!(file.size(), LIMIT as u64);
    assert_eq!(file.media_type, "image/webp");
    assert_eq!(file.name, None);
    let named = InlineFile::new(Vec::new(), "text/plain")
        .unwrap()
        .name("empty.txt");
    assert_eq!(named.name.as_deref(), Some("empty.txt"));
    assert_eq!(named.size(), 0);

    let refused = InlineFile::new(bytes(LIMIT + 1), "image/webp").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileTooLarge);
    assert!(refused.to_string().contains("262144"), "{refused}");
}

#[test]
fn an_inline_file_is_written_read_back_and_cleared() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    // Four blocks of 64 KiB and a shorter fifth.
    let file = InlineFile::new(bytes(200_000), "image/webp")
        .unwrap()
        .name("whiteboard.webp");
    let task = now(space.create("tasks", [("preview", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];
    assert_eq!(preview(&space, task), Some(file));

    let empty = InlineFile::new(Vec::new(), "application/octet-stream").unwrap();
    now(space.update("tasks", task, [("preview", Value::from(empty.clone()))])).unwrap();
    assert_eq!(preview(&space, task), Some(empty));

    now(space.update("tasks", task, [("preview", Value::clear())])).unwrap();
    assert_eq!(preview(&space, task), None);
}

#[test]
fn a_file_field_takes_only_an_inline_file_and_holds_no_other_kind() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let file = Value::from(InlineFile::new(vec![1, 2, 3], "image/png").unwrap());
    for (field, value) in [
        ("preview", Value::from("a file")),
        ("preview", Value::from(3)),
        ("title", file.clone()),
        ("priority", file.clone()),
    ] {
        let refused = now(space.create("tasks", [(field, value)])).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{field}");
    }
    let task = now(space.create("tasks", [("preview", file)])).unwrap().ids[0];
    let read = now(space.get("tasks", task)).unwrap().unwrap();
    assert_eq!(
        read.get::<&str>("preview").unwrap_err().code(),
        ErrorCode::InvalidValue
    );
}

#[test]
fn a_file_grown_past_the_limit_after_new_is_refused_and_nothing_is_written() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let mut file = InlineFile::new(bytes(LIMIT), "image/webp").unwrap();
    file.bytes.push(0);
    let refused = now(space.create(
        "tasks",
        [
            ("title", Value::from("with a large preview")),
            ("preview", Value::from(file)),
        ],
    ))
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileTooLarge);
    let page = now(db.find(&db.index("tasks", "byPriority").unwrap().take(10))).unwrap();
    assert!(page.items.is_empty());
}

#[test]
fn a_personal_inline_file_is_written_and_read_back() {
    let db = open();
    let space = now(db.spaces().create()).unwrap();
    let photo = InlineFile::new(bytes(70_000), "image/jpeg")
        .unwrap()
        .name("me.jpg");
    let project = now(space.create(
        "projects",
        [
            ("name", Value::from("Anna")),
            ("photo", Value::from(photo.clone())),
        ],
    ))
    .unwrap()
    .ids[0];
    let read = now(space.get("projects", project)).unwrap().unwrap();
    assert_eq!(read.get::<InlineFile>("photo").unwrap(), Some(photo));
}

#[test]
fn a_move_carries_an_inline_file_to_the_other_space() {
    let db = open();
    let personal = now(db.spaces().create()).unwrap();
    let shared = now(db.spaces().create()).unwrap();
    let file = InlineFile::new(bytes(100_000), "image/webp").unwrap();
    let task = now(personal.create(
        "tasks",
        [
            ("title", Value::from("a note")),
            ("preview", Value::from(file.clone())),
        ],
    ))
    .unwrap()
    .ids[0];
    let read = now(personal.get("tasks", task)).unwrap().unwrap();
    now(personal.move_objects(&[read], &shared)).unwrap();
    assert_eq!(preview(&shared, task), Some(file));
}
