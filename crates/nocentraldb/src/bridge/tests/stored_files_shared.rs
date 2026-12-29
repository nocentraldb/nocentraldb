//! A stored file named by a session that never gave it out (NOC-853, part
//! 1; pm, 2026-12-29): a second page on the same database, as when another
//! tab takes it over, and a page after a reload. The bridge finds the file
//! through the places the view keeps for it (`View::file_places`): the
//! field of an object that refers to it gives its reference. A file whose
//! every place refers to it no longer, such as a value a later write
//! replaced, is `invalidValue`; the session that added it still names it.

use ncdb_core::cbor::Value;

use super::shared::Dir;
use super::{Bridge, code, field, map, ok, text};
use crate::bridge::{Databases, VERSION};

fn lock() -> String {
    let lock = super::LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""original""#));
    lock
}

fn session(databases: &Databases) -> Bridge {
    let mut session = databases.session();
    ok(
        &mut session,
        "open",
        map(&[
            ("lock", text(&lock())),
            ("name", text("photos")),
            ("version", text(VERSION)),
        ]),
    );
    session
}

fn add(bridge: &mut Bridge, space: &Value, byte: u8) -> Value {
    ok(
        bridge,
        "files.add",
        map(&[
            ("space", space.clone()),
            ("bytes", Value::Bytes(vec![byte; 5_000])),
            ("type", text("image/jpeg")),
        ]),
    )
}

fn set(bridge: &mut Bridge, space: &Value, task: Option<&Value>, file: &Value) -> Value {
    let op = match task {
        None => "create",
        Some(_) => "update",
    };
    let written = super::fields::write(
        bridge,
        space,
        vec![super::fields::op(
            op,
            "tasks",
            task,
            map(&[("original", file.clone())]),
        )],
    );
    written
        .into_iter()
        .next()
        .unwrap_or_else(|| task.unwrap().clone())
}

fn on(space: &Value, file: &Value) -> Value {
    map(&[("space", space.clone()), ("file", file.clone())])
}

#[test]
fn a_second_session_names_a_file_the_first_one_gave_out() {
    let dir = Dir::new("files-second");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = session(&databases);
    let mut second = session(&databases);
    let space = ok(&mut first, "spaces.create", map(&[]));
    let file = add(&mut first, &space, 7);
    set(&mut first, &space, None, &file);

    assert_eq!(
        field(&ok(&mut second, "files.open", on(&space, &file)), "state"),
        Some(&text("here"))
    );
    assert_eq!(
        ok(&mut second, "files.read", on(&space, &file)),
        Value::Bytes(vec![7; 5_000])
    );
    // And sets it in another object, which reads it back as the same.
    let other = set(&mut second, &space, None, &file);
    let read = super::fields::fields(&mut second, &space, "tasks", &other);
    assert_eq!(field(&read, "original"), Some(&file));
}

#[test]
fn a_page_after_a_reload_names_the_files_it_read_before() {
    let dir = Dir::new("files-reload");
    let databases = Databases::with_key_files(&dir.0);
    let mut page = session(&databases);
    let space = ok(&mut page, "spaces.create", map(&[]));
    let file = add(&mut page, &space, 9);
    set(&mut page, &space, None, &file);
    drop(page);

    let mut reloaded = session(&databases);
    assert_eq!(
        ok(&mut reloaded, "files.read", on(&space, &file)),
        Value::Bytes(vec![9; 5_000])
    );
}

#[test]
fn a_file_no_field_refers_to_any_longer_is_refused_but_where_it_was_added() {
    let dir = Dir::new("files-replaced");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = session(&databases);
    let mut second = session(&databases);
    let space = ok(&mut first, "spaces.create", map(&[]));
    let old = add(&mut first, &space, 1);
    let task = set(&mut first, &space, None, &old);
    let new = add(&mut first, &space, 2);
    set(&mut first, &space, Some(&task), &new);

    assert_eq!(
        code(&mut second, "files.open", on(&space, &old)),
        "invalidValue"
    );
    assert_eq!(
        field(&ok(&mut second, "files.open", on(&space, &new)), "state"),
        Some(&text("here"))
    );
    assert_eq!(
        field(&ok(&mut first, "files.open", on(&space, &old)), "state"),
        Some(&text("here")),
        "the session that added it"
    );
}

#[test]
fn a_file_this_session_cleared_or_replaced_writes_back_as_an_undo() {
    let dir = Dir::new("files-undo");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = session(&databases);
    let space = ok(&mut first, "spaces.create", map(&[]));
    let file = add(&mut first, &space, 3);
    let task = set(&mut first, &space, None, &file);
    // Another page writes it, so it was not added in this session.
    let mut second = session(&databases);
    let other = add(&mut second, &space, 4);
    let read = super::fields::fields(&mut second, &space, "tasks", &task);
    let original = field(&read, "original").unwrap().clone();

    // Cleared, then written back.
    set(&mut second, &space, Some(&task), &Value::Null);
    set(&mut second, &space, Some(&task), &original);
    // Replaced, then written back.
    set(&mut second, &space, Some(&task), &other);
    set(&mut second, &space, Some(&task), &original);
    let read = super::fields::fields(&mut second, &space, "tasks", &task);
    assert_eq!(field(&read, "original"), Some(&original));

    // A page that did not write the change still has to read it again.
    set(&mut first, &space, Some(&task), &Value::Null);
    let mut third = session(&databases);
    assert_eq!(
        code(&mut third, "files.open", on(&space, &original)),
        "invalidValue"
    );
}

#[test]
fn a_file_of_a_deleted_object_writes_back_into_another() {
    let dir = Dir::new("files-deleted");
    let databases = Databases::with_key_files(&dir.0);
    let mut first = session(&databases);
    let space = ok(&mut first, "spaces.create", map(&[]));
    let file = add(&mut first, &space, 6);
    let task = set(&mut first, &space, None, &file);
    let delete = map(&[
        ("op", text("delete")),
        ("collection", text("tasks")),
        ("id", task),
    ]);
    ok(
        &mut first,
        "write",
        map(&[
            ("space", space.clone()),
            ("ops", Value::Array(vec![delete])),
        ]),
    );
    // Another page, which never named the file, writes it into a new task:
    // the deleted object still refers to it.
    let mut second = session(&databases);
    let other = set(&mut second, &space, None, &file);
    let read = super::fields::fields(&mut second, &space, "tasks", &other);
    assert_eq!(field(&read, "original"), Some(&file));
}
