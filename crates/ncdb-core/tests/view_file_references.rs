//! The stored files the objects refer to (RFC 0006, "Where the view
//! lives"; pm, 2026-12-21, NOC-853): the view keeps a row for each field of
//! a live object whose value is a stored file's reference, with the member
//! whose change wrote the reference. A clear, or the object's deletion,
//! removes it. A file two fields refer to is named after the member whose
//! reference this device folded first. A view from before the table, or
//! one an older core folded into since, gains its rows on the next open.

mod support;

#[path = "support/member.rs"]
mod member;
#[path = "support/view.rs"]
mod view_support;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::collections::BTreeSet;

use ncdb_core::basic::{BasicValue, Kind, Write};
use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::{Header, Kind as ChangeKind, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, ObjectId, OperationId, SpaceId};
use ncdb_core::model_lock::{self, ModelLock};
use ncdb_core::sealed_file::FileId;
use ncdb_core::view::{ReferencedFile, View};

use member::*;
use view_support::*;

const T: ObjectId = ObjectId([0x11; 16]);
const U: ObjectId = ObjectId([0x12; 16]);

/// The task's stored file.
const ORIGINAL: &str = "original";

/// The space an object moves to.
const NEW: SpaceId = SpaceId([0x5a; 16]);

/// The file most tests refer to.
const FILE: FileId = FileId([1; 32]);

/// The view tests' lock, with a stored file's field on the task.
fn file_lock() -> ModelLock {
    let mut lock = lock();
    let mut field = lock.field(TASK, TITLE).unwrap().clone();
    field.kind = model_lock::Kind::File { inline: false };
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.insert(ORIGINAL.into(), field);
    lock
}

fn write(value: Value) -> Write {
    Write {
        id: OperationId {
            change: ChangeId([0; 32]),
            position: 0,
        },
        author: member(0),
        stamp: Hlc(0),
        value,
        replaces: BTreeSet::new(),
    }
}

/// The reference of the file `id`.
fn reference(id: FileId) -> Value {
    Value::Map(
        [
            (Key::Unsigned(1), Value::Bytes(id.0.to_vec())),
            (Key::Unsigned(2), Value::Bytes(vec![2; 32])),
            (Key::Unsigned(3), Value::Unsigned(100)),
            (Key::Unsigned(4), Value::Text("image/jpeg".into())),
        ]
        .into(),
    )
}

/// A change of `author`, its `sequence`-th, with `operations`.
fn change(author: u8, sequence: u64, operations: Vec<Operation>) -> Vec<u8> {
    let payload = Payload::new(Hlc(sequence), BTreeSet::new(), operations).encode();
    frame(sealed_header(author, sequence, 0, payload), GOOD)
}

/// A change of the founder in [`NEW`], its `sequence`-th.
fn in_new(sequence: u64, operations: Vec<Operation>) -> Vec<u8> {
    let payload = Payload::new(Hlc(sequence), BTreeSet::new(), operations).encode();
    let header = Header::new(
        NEW,
        member(FOUNDER),
        sequence,
        0,
        ChangeKind::SEALED,
        payload,
        SUITE,
    );
    frame(header, GOOD)
}

fn create(object: ObjectId) -> Operation {
    field_op::create(object, TASK)
}

/// A set of the stored file's field of `object` to `value`.
fn set(object: ObjectId, value: Value) -> Operation {
    let stored = BasicValue {
        kind: Kind::StoredFile,
    };
    field_op::encode(&stored, &write(value), object, TASK, ORIGINAL)
}

/// A view in `db` that received the space's control changes: the key
/// envelope, and member 1 added.
fn opened(db: &MemDb) -> (View, Control) {
    let mut view = View::open(&db.0, &file_lock()).unwrap();
    let mut checks = Control::default();
    view.receive(&envelope(FOUNDER, 1, 0), &mut checks).unwrap();
    view.receive(&membership(FOUNDER, 2, 1, 0), &mut checks)
        .unwrap();
    (view, checks)
}

fn checks(_: SpaceId) -> Control {
    Control::default()
}

fn referenced(view: &View) -> Vec<ReferencedFile> {
    view.referenced_files_not_held().unwrap()
}

fn task_file(object: ObjectId, file: FileId) -> ReferencedFile {
    ReferencedFile {
        space: SPACE,
        collection: TASK.to_owned(),
        object,
        field: ORIGINAL.to_owned(),
        file,
    }
}

#[test]
fn a_reference_names_its_file_and_its_writer_until_the_device_holds_it() {
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    let written = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
    view.receive(&written, &mut control).unwrap();

    assert_eq!(
        view.file_author(SPACE, FILE).unwrap(),
        Some(member(FOUNDER))
    );
    assert_eq!(referenced(&view), vec![task_file(T, FILE)]);
    view.note_stored_file(SPACE, FILE, 200).unwrap();
    assert_eq!(referenced(&view), vec![]);
    // The author stays: the reference does.
    assert_eq!(
        view.file_author(SPACE, FILE).unwrap(),
        Some(member(FOUNDER))
    );
}

#[test]
fn a_clear_a_new_value_and_a_deletion_leave_the_reference_no_longer_live_and_a_restore_makes_it_live()
 {
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    let other = FileId([3; 32]);
    let written = change(
        FOUNDER,
        3,
        vec![
            create(T),
            set(T, reference(FILE)),
            create(U),
            set(U, reference(other)),
        ],
    );
    view.receive(&written, &mut control).unwrap();
    assert_eq!(referenced(&view).len(), 2);

    // A new value: the old file is no longer referred to, but keeps its
    // writer.
    let replaced = change(FOUNDER, 4, vec![set(T, reference(FileId([4; 32])))]);
    view.receive(&replaced, &mut control).unwrap();
    assert_eq!(
        referenced(&view),
        vec![task_file(T, FileId([4; 32])), task_file(U, other)]
    );
    assert_eq!(
        view.file_author(SPACE, FILE).unwrap(),
        Some(member(FOUNDER))
    );
    let cleared = change(FOUNDER, 5, vec![set(T, Value::Null)]);
    view.receive(&cleared, &mut control).unwrap();
    assert_eq!(
        view.file_author(SPACE, FileId([4; 32])).unwrap(),
        Some(member(FOUNDER))
    );
    let deleted = change(
        FOUNDER,
        6,
        vec![field_op::delete(U, TASK, &write(Value::Bool(true)))],
    );
    view.receive(&deleted, &mut control).unwrap();
    assert_eq!(referenced(&view), vec![]);
    assert_eq!(
        view.file_author(SPACE, other).unwrap(),
        Some(member(FOUNDER))
    );

    // A restore makes the reference live again.
    let restored = change(
        FOUNDER,
        7,
        vec![field_op::delete(U, TASK, &write(Value::Bool(false)))],
    );
    view.receive(&restored, &mut control).unwrap();
    assert_eq!(referenced(&view), vec![task_file(U, other)]);
}

#[test]
fn a_move_removes_the_old_space_s_reference_and_leaves_the_new_space_s_live() {
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    let written = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
    view.receive(&written, &mut control).unwrap();
    let to_new = write(Value::Bytes(NEW.0.to_vec()));
    let moved = change(FOUNDER, 4, vec![field_op::move_object(T, TASK, &to_new)]);
    view.receive(&moved, &mut control).unwrap();
    // The object's second change, in the space it moved to.
    let from_old = write(Value::Map(
        [(Key::Unsigned(1), Value::Bytes(SPACE.0.to_vec()))].into(),
    ));
    let arrived = in_new(
        5,
        vec![
            create(T),
            field_op::moved_from(T, TASK, &from_old),
            set(T, reference(FILE)),
        ],
    );
    view.receive(&arrived, &mut control).unwrap();

    assert_eq!(
        referenced(&view),
        vec![ReferencedFile {
            space: NEW,
            ..task_file(T, FILE)
        }]
    );
    // The old space keeps nothing of the moved object's fields, its file's
    // id included (RFC 0016; pm, 2026-12-22).
    assert_eq!(view.file_author(SPACE, FILE).unwrap(), None);
    assert_eq!(view.file_author(NEW, FILE).unwrap(), Some(member(FOUNDER)));
}

#[test]
fn a_file_two_fields_refer_to_is_named_after_the_reference_that_arrived_first() {
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    let first = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
    view.receive(&first, &mut control).unwrap();
    // Member 1 writes the same file into a second task.
    let second = change(1, 1, vec![create(U), set(U, reference(FILE))]);
    view.receive(&second, &mut control).unwrap();
    assert_eq!(
        referenced(&view),
        vec![task_file(T, FILE), task_file(U, FILE)]
    );
    assert_eq!(
        view.file_author(SPACE, FILE).unwrap(),
        Some(member(FOUNDER))
    );

    // Once the first reference goes, the second names its own writer.
    let cleared = change(FOUNDER, 4, vec![set(T, Value::Null)]);
    view.receive(&cleared, &mut control).unwrap();
    assert_eq!(view.file_author(SPACE, FILE).unwrap(), Some(member(1)));
}

#[test]
fn a_file_names_the_local_position_of_the_first_change_that_referred_to_it() {
    // A push sends the changes before the first one that names a file not
    // up yet (RFC 0022; NOC-1097).
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    assert_eq!(view.first_reference_position(SPACE, FILE).unwrap(), None);
    let first = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
    view.receive(&first, &mut control).unwrap();
    let at = view.newest_local_position().unwrap();
    let second = change(1, 1, vec![create(U), set(U, reference(FILE))]);
    view.receive(&second, &mut control).unwrap();
    assert_eq!(
        view.first_reference_position(SPACE, FILE).unwrap(),
        Some(at)
    );

    // A later write that replaces it leaves the first change naming it.
    let cleared = change(FOUNDER, 4, vec![set(T, Value::Null)]);
    view.receive(&cleared, &mut control).unwrap();
    assert_eq!(
        view.first_reference_position(SPACE, FILE).unwrap(),
        Some(at)
    );
}

#[test]
fn the_reference_that_arrived_first_names_the_file_whatever_its_object_s_id() {
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    // The first reference sits on the object with the larger id.
    let first = change(FOUNDER, 3, vec![create(U), set(U, reference(FILE))]);
    view.receive(&first, &mut control).unwrap();
    let second = change(1, 1, vec![create(T), set(T, reference(FILE))]);
    view.receive(&second, &mut control).unwrap();
    assert_eq!(
        view.file_author(SPACE, FILE).unwrap(),
        Some(member(FOUNDER))
    );
}

#[test]
fn a_view_from_before_the_table_gains_its_references_on_open() {
    let db = MemDb::new();
    let keep = db.connect();
    {
        let (mut view, mut control) = opened(&db);
        let written = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
        view.receive(&written, &mut control).unwrap();
    }
    // As a core before the table left it.
    keep.execute_batch(
        "DROP TABLE file_references;
         DELETE FROM meta WHERE key LIKE 'file\\_references%' ESCAPE '\\';",
    )
    .unwrap();

    let view = View::open_with(&db.0, &file_lock(), checks).unwrap();
    assert_eq!(referenced(&view), vec![task_file(T, FILE)]);
    assert_eq!(
        view.file_author(SPACE, FILE).unwrap(),
        Some(member(FOUNDER))
    );
}

#[test]
fn a_view_an_older_core_folded_into_gains_the_references_it_missed_on_open() {
    let db = MemDb::new();
    let keep = db.connect();
    let marker = || -> Vec<(String, String)> {
        keep.prepare("SELECT key, value FROM meta WHERE key LIKE 'file\\_references%' ESCAPE '\\' ORDER BY key")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let before = {
        let (mut view, mut control) = opened(&db);
        let created = change(FOUNDER, 3, vec![create(T)]);
        view.receive(&created, &mut control).unwrap();
        let before = marker();
        assert!(!before.is_empty(), "the view records how far it kept them");
        let written = change(FOUNDER, 4, vec![set(T, reference(FILE))]);
        view.receive(&written, &mut control).unwrap();
        before
    };
    // As an older core leaves it: it folded the set, but kept neither the
    // reference nor the record.
    keep.execute("DELETE FROM file_references", ()).unwrap();
    for (key, value) in &before {
        keep.execute("UPDATE meta SET value = ?2 WHERE key = ?1", (key, value))
            .unwrap();
    }

    let view = View::open_with(&db.0, &file_lock(), checks).unwrap();
    assert_eq!(referenced(&view), vec![task_file(T, FILE)]);
}

/// The keys of `meta` that record how far the table was kept.
fn markers(conn: &rusqlite::Connection) -> Vec<(String, String)> {
    conn.prepare(
        "SELECT key, value FROM meta WHERE key LIKE 'file\\_references%' ESCAPE '\\' ORDER BY key",
    )
    .unwrap()
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

#[test]
fn a_refill_keeps_the_order_of_the_log_and_the_references_no_longer_live() {
    let db = MemDb::new();
    let keep = db.connect();
    {
        let (mut view, mut control) = opened(&db);
        // The first reference sits on the object with the larger id.
        let first = change(FOUNDER, 3, vec![create(U), set(U, reference(FILE))]);
        view.receive(&first, &mut control).unwrap();
        let second = change(1, 1, vec![create(T), set(T, reference(FILE))]);
        view.receive(&second, &mut control).unwrap();
        let cleared = change(FOUNDER, 4, vec![set(U, Value::Null)]);
        view.receive(&cleared, &mut control).unwrap();
    }
    keep.execute(
        "UPDATE meta SET value = 'none' WHERE key = 'file_references_log'",
        (),
    )
    .unwrap();

    let view = View::open_with(&db.0, &file_lock(), checks).unwrap();
    assert_eq!(referenced(&view), vec![task_file(T, FILE)]);
    // The live reference names the file; the one cleared stays, not live.
    assert_eq!(view.file_author(SPACE, FILE).unwrap(), Some(member(1)));
    let rows: i64 = keep
        .query_row(
            "SELECT count(*) FROM file_references WHERE live = 0",
            (),
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1);
}

#[test]
fn another_model_s_hash_fills_the_table_anew_on_open() {
    let db = MemDb::new();
    let keep = db.connect();
    {
        let (mut view, mut control) = opened(&db);
        let written = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
        view.receive(&written, &mut control).unwrap();
    }
    keep.execute_batch(
        "DELETE FROM file_references;
         UPDATE meta SET value = 'another' WHERE key = 'file_references_model';",
    )
    .unwrap();

    let view = View::open_with(&db.0, &file_lock(), checks).unwrap();
    assert_eq!(referenced(&view), vec![task_file(T, FILE)]);
}

#[test]
fn an_open_whose_record_matches_does_not_fill_the_table_anew() {
    let db = MemDb::new();
    let keep = db.connect();
    {
        let (mut view, mut control) = opened(&db);
        let written = change(FOUNDER, 3, vec![create(T), set(T, reference(FILE))]);
        view.receive(&written, &mut control).unwrap();
    }
    let before = markers(&keep);
    // A row no fold wrote: a refill would drop it.
    keep.execute(
        "INSERT INTO file_references
         (space_id, collection, object_id, field, file_id, author, folded, live)
         VALUES (?1, 'task', ?2, 'original', ?3, ?4, 1, 1)",
        (SPACE.0, U.0, [9u8; 32], member(FOUNDER).0),
    )
    .unwrap();

    let view = View::open_with(&db.0, &file_lock(), checks).unwrap();
    assert_eq!(markers(&keep), before);
    assert_eq!(
        referenced(&view),
        vec![task_file(T, FILE), task_file(U, FileId([9; 32]))]
    );
}

#[test]
fn the_places_of_a_file_list_live_references_first_then_in_the_order_they_arrived() {
    let db = MemDb::new();
    let (mut view, mut control) = opened(&db);
    assert_eq!(view.file_places(SPACE, FILE).unwrap(), vec![]);
    let written = change(
        FOUNDER,
        3,
        vec![
            create(T),
            set(T, reference(FILE)),
            create(U),
            set(U, reference(FILE)),
        ],
    );
    view.receive(&written, &mut control).unwrap();
    assert_eq!(
        view.file_places(SPACE, FILE).unwrap(),
        vec![task_file(T, FILE), task_file(U, FILE)]
    );

    // A new value of the first leaves its place last: no longer live.
    let replaced = change(FOUNDER, 4, vec![set(T, reference(FileId([4; 32])))]);
    view.receive(&replaced, &mut control).unwrap();
    assert_eq!(
        view.file_places(SPACE, FILE).unwrap(),
        vec![task_file(U, FILE), task_file(T, FILE)]
    );
    // Another space holds none of them.
    assert_eq!(view.file_places(NEW, FILE).unwrap(), vec![]);
}
