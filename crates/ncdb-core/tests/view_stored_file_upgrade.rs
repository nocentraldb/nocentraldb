//! A view an older core folded, before it knew the stored file's field
//! (RFC 0022, "How a field refers to a stored file"): the older core named
//! the field of `ncdb/file` without `inline` as unregistered, gave it no
//! column and parked each set on it as an unknown type. The first open by
//! this core migrates the view in place: it adds the field's column and
//! folds the sets it parked, as it does for a plugin registered at a later
//! open (RFC 0011, "A type that is not registered"). The view then equals
//! one this core folded from the start.
//!
//! The older view is made by hand: this core's view of the changes before
//! the set, the field's column dropped and the older model's hash in
//! `meta`, then the set's change appended with its operation parked as the
//! older core parked it.

mod support;

#[path = "support/member.rs"]
mod member;
#[path = "support/view.rs"]
mod view_support;

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so every test runs on both targets (NOC-10).
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::basic::{BasicValue, Kind, Write};
use ncdb_core::cbor::{Key, Value};
use ncdb_core::change::{Change, Operation, Payload};
use ncdb_core::clock::Hlc;
use ncdb_core::field::FieldType;
use ncdb_core::field_op;
use ncdb_core::ids::{ChangeId, ObjectId, OperationId, SpaceId};
use ncdb_core::log::State;
use ncdb_core::model_lock::{self, ModelLock};
use ncdb_core::view::{FieldState, Model, View};

use member::*;
use view_support::*;

const T: ObjectId = ObjectId([0x11; 16]);

/// The task's stored file.
const ORIGINAL: &str = "original";

/// The view tests' lock, with a stored file's field on the task.
fn file_lock() -> ModelLock {
    let mut lock = lock();
    let mut field = lock.field(TASK, TITLE).unwrap().clone();
    field.kind = model_lock::Kind::File { inline: false };
    let task = lock.collections.get_mut(TASK).unwrap();
    task.fields.insert(ORIGINAL.into(), field);
    lock
}

/// The model an older core folded [`file_lock`] by: the stored file's
/// field named unregistered, with no field type.
fn older_model() -> Model {
    let mut model = Model::from_lock(&file_lock()).unwrap();
    model.collections.get_mut(TASK).unwrap().remove(ORIGINAL);
    model.unregistered.insert(
        TASK.into(),
        BTreeMap::from([(ORIGINAL.to_owned(), ("ncdb/file".to_owned(), 1))]),
    );
    model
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

fn reference() -> Value {
    Value::Map(
        [
            (Key::Unsigned(1), Value::Bytes(vec![1; 32])),
            (Key::Unsigned(2), Value::Bytes(vec![2; 32])),
            (Key::Unsigned(3), Value::Unsigned(100)),
            (Key::Unsigned(4), Value::Text("image/jpeg".into())),
        ]
        .into(),
    )
}

fn change(sequence: u64, operations: Vec<Operation>) -> Vec<u8> {
    let payload = Payload::new(Hlc(sequence), BTreeSet::new(), operations).encode();
    frame(sealed_header(FOUNDER, sequence, 0, payload), GOOD)
}

/// The control change, a task created with a title, and the change that
/// sets the task's stored file.
fn frames() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let text = BasicValue { kind: Kind::Text };
    let created = change(
        2,
        vec![
            field_op::create(T, TASK),
            field_op::encode(&text, &write(Value::Text("a".into())), T, TASK, TITLE),
        ],
    );
    let stored = BasicValue {
        kind: Kind::StoredFile,
    };
    let set = change(
        3,
        vec![field_op::encode(
            &stored,
            &write(reference()),
            T,
            TASK,
            ORIGINAL,
        )],
    );
    (envelope(FOUNDER, 1, 0), created, set)
}

/// The checks of a view opened again: they learn the control changes from
/// the log.
fn checks(_: SpaceId) -> Control {
    Control::default()
}

/// A view in `db` as an older core left it, with the set of the stored
/// file appended and parked when `with_set`.
fn older(db: &MemDb, with_set: bool) {
    let (control, created, set) = frames();
    let mut view = View::open(&db.0, &file_lock()).unwrap();
    let mut checks = Control::default();
    view.receive(&control, &mut checks).unwrap();
    view.receive(&created, &mut checks).unwrap();
    drop(view);
    let conn = db.connect();
    let column: bool = conn
        .query_row(
            "SELECT count(*) > 0 FROM pragma_table_info('c_task') WHERE name = 'f_original'",
            (),
            |row| row.get(0),
        )
        .unwrap();
    if column {
        conn.execute("ALTER TABLE \"c_task\" DROP COLUMN \"f_original\"", ())
            .unwrap();
    }
    let hash: String = older_model()
        .hash()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    conn.execute("UPDATE meta SET value = ?1 WHERE key = 'model'", [hash])
        .unwrap();
    if with_set {
        let id = Change::decode(&set).unwrap().id();
        conn.execute(
            "INSERT INTO log (space_id, change_id, state, frame) VALUES (?1, ?2, 'folded', ?3)",
            (SPACE.0, id.0, &set),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO parked (space_id, change_id, position, reason)
             VALUES (?1, ?2, 0, 'unknown_type')",
            (SPACE.0, id.0),
        )
        .unwrap();
    }
}

/// The view's tables as [`view_bytes`] gives them, with each table's
/// columns in the order of their names: a migration in place adds a column
/// last, where a fresh view orders the columns by field.
fn by_name(conn: &rusqlite::Connection) -> Vec<u8> {
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
             AND (name = 'objects' OR name LIKE 'c\\_%' ESCAPE '\\' OR name LIKE 'fs\\_%' ESCAPE '\\')",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let copy = rusqlite::Connection::open_in_memory().unwrap();
    for table in tables {
        let mut columns: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .unwrap()
            .query_map([&table], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        columns.sort();
        let list = columns
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let rows: Vec<Vec<rusqlite::types::Value>> = conn
            .prepare(&format!("SELECT {list} FROM \"{table}\""))
            .unwrap()
            .query_map([], |row| {
                (0..columns.len())
                    .map(|i| row.get(i))
                    .collect::<Result<_, _>>()
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        copy.execute_batch(&format!("CREATE TABLE \"{table}\" ({list})"))
            .unwrap();
        let marks = vec!["?"; columns.len()].join(", ");
        for row in rows {
            copy.execute(
                &format!("INSERT INTO \"{table}\" VALUES ({marks})"),
                rusqlite::params_from_iter(row),
            )
            .unwrap();
        }
    }
    view_bytes(&copy)
}

#[test]
fn the_first_open_by_this_core_folds_a_stored_files_set_an_older_core_parked() {
    let db = MemDb::new();
    let keep = db.connect();
    older(&db, true);
    let view = View::open_with(&db.0, &file_lock(), checks).unwrap();

    let (_, _, set) = frames();
    let id = Change::decode(&set).unwrap().id();
    assert_eq!(
        view.state(SPACE, id),
        Some(State::Folded { parked: vec![] })
    );
    let row = view.get(SPACE, TASK, T).unwrap().unwrap();
    let Some(FieldState::Basic(state)) = row.fields.get(ORIGINAL) else {
        panic!("the stored file is folded: {:?}", row.fields.get(ORIGINAL));
    };
    let read = BasicValue {
        kind: Kind::StoredFile,
    }
    .read(state);
    assert_eq!(read.value.map(|entry| entry.value), Some(reference()));
    drop(view);

    let fresh = MemDb::new();
    let _keep_fresh = fresh.connect();
    let mut expected = View::open(&fresh.0, &file_lock()).unwrap();
    let (control, created, set) = frames();
    let mut control_checks = Control::default();
    for frame in [&control, &created, &set] {
        expected.receive(frame, &mut control_checks).unwrap();
    }
    drop(expected);
    assert_eq!(by_name(&db.connect()), by_name(&fresh.connect()));
    drop(keep);
}

#[test]
fn an_older_view_with_nothing_parked_migrates_without_the_members_checks() {
    let db = MemDb::new();
    let keep = db.connect();
    older(&db, false);
    // Folding the whole log again would need the checks; a migration in
    // place, with nothing parked to open, does not.
    let view = View::open(&db.0, &file_lock()).unwrap();
    let row = view.get(SPACE, TASK, T).unwrap().unwrap();
    assert!(row.fields.contains_key(TITLE));
    drop(view);
    drop(keep);
}
