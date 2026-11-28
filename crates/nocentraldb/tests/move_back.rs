//! Moving an object back to the space it came from (RFC 0016, "Moving
//! back, and moving again"; NOC-562): the move back writes a create in the
//! old space with the same id and the current state, and sets the old
//! space's move to `null`, which replaces the move its trace holds. The old
//! space then reads the object live again, with the values the space it
//! comes back from read, and the space it comes back from keeps a trace.

mod support;

use nocentraldb::{Db, Object, ObjectId, OpenOptions, Space, Value};
use support::{LOCK, now};

fn open() -> Db {
    now(Db::open(OpenOptions::new(LOCK).in_memory())).unwrap()
}

fn read(space: &Space, collection: &str, id: ObjectId) -> Object {
    now(space.get(collection, id)).unwrap().unwrap()
}

/// Moves the objects `ids` of `collection` from `from` to `to`.
fn move_all(from: &Space, to: &Space, objects: &[(&str, ObjectId)]) -> nocentraldb::Moved {
    let read: Vec<Object> = objects
        .iter()
        .map(|(collection, id)| read(from, collection, *id))
        .collect();
    now(from.move_objects(&read, to)).unwrap()
}

#[test]
fn a_move_back_of_an_object_with_no_written_fields_reads_live_again() {
    let db = open();
    let personal = now(db.spaces().create()).unwrap();
    let shared = now(db.spaces().create()).unwrap();
    let t = now(personal.create("tasks", [])).unwrap().ids[0];
    move_all(&personal, &shared, &[("tasks", t)]);

    move_all(&shared, &personal, &[("tasks", t)]);

    let back = read(&personal, "tasks", t);
    assert_eq!(back.moved_to(), None, "the old space reads it live");
    assert_eq!(back.get::<&str>("title").unwrap(), None);
    assert_eq!(read(&shared, "tasks", t).moved_to(), Some(personal.id()));
    // A live object takes writes again.
    now(personal.update("tasks", t, [("title", Value::from("back"))])).unwrap();
    assert_eq!(
        read(&personal, "tasks", t).get::<&str>("title").unwrap(),
        Some("back")
    );
}

#[test]
fn a_move_back_writes_the_values_the_space_it_comes_back_from_reads() {
    let db = open();
    let personal = now(db.spaces().create()).unwrap();
    let shared = now(db.spaces().create()).unwrap();
    let written = now(personal.write(|tx| {
        let project = tx.create("projects", [("name", Value::from("Launch"))])?;
        tx.create(
            "tasks",
            [
                ("title", Value::from("Write the notes")),
                ("priority", Value::from(2)),
                ("tags", Value::add(["docs"])),
                ("project", Value::from(project)),
            ],
        )?;
        Ok(())
    }))
    .unwrap();
    let (p, t) = (written.ids[0], written.ids[1]);
    let both = [("projects", p), ("tasks", t)];
    move_all(&personal, &shared, &both);
    now(shared.update(
        "tasks",
        t,
        [
            ("title", Value::from("Ship the notes")),
            ("tags", Value::add(["release"])),
        ],
    ))
    .unwrap();

    move_all(&shared, &personal, &both);

    let task = read(&personal, "tasks", t);
    assert_eq!(task.moved_to(), None);
    assert_eq!(task.get::<&str>("title").unwrap(), Some("Ship the notes"));
    assert_eq!(task.get::<i64>("priority").unwrap(), Some(2));
    let tags = task.get::<&[Value]>("tags").unwrap().unwrap();
    assert_eq!(tags, [Value::from("docs"), Value::from("release")]);
    assert_eq!(task.get::<ObjectId>("project").unwrap(), Some(p));
    let project = read(&personal, "projects", p);
    assert_eq!(project.moved_to(), None);
    assert_eq!(project.get::<&str>("name").unwrap(), Some("Launch"));
    for (collection, id) in both {
        assert_eq!(
            read(&shared, collection, id).moved_to(),
            Some(personal.id())
        );
    }
}

#[test]
fn an_object_moved_back_moves_again_with_no_conflict_from_its_old_values() {
    // The move back's values replace what the old space held before the
    // first move: a third move finds no conflict to resolve.
    let db = open();
    let personal = now(db.spaces().create()).unwrap();
    let shared = now(db.spaces().create()).unwrap();
    let third = now(db.spaces().create()).unwrap();
    let t = now(personal.create("tasks", [("title", Value::from("first"))]))
        .unwrap()
        .ids[0];
    move_all(&personal, &shared, &[("tasks", t)]);
    now(shared.update("tasks", t, [("title", Value::from("second"))])).unwrap();
    move_all(&shared, &personal, &[("tasks", t)]);

    let moved = move_all(&personal, &third, &[("tasks", t)]);

    assert!(moved.conflicts.is_empty(), "{:?}", moved.conflicts);
    let there = read(&third, "tasks", t);
    assert_eq!(there.get::<&str>("title").unwrap(), Some("second"));
    assert_eq!(read(&personal, "tasks", t).moved_to(), Some(third.id()));
}

#[test]
fn a_field_cleared_and_a_set_element_removed_in_the_space_it_comes_back_from_stay_so() {
    // The old space's log still holds what it read before the first move;
    // the move back writes the difference to it, so a value the object
    // lost meanwhile does not come back.
    let db = open();
    let personal = now(db.spaces().create()).unwrap();
    let shared = now(db.spaces().create()).unwrap();
    let t = now(personal.create(
        "tasks",
        [
            ("title", Value::from("first")),
            ("status", Value::from("open")),
            ("tags", Value::add(["docs", "release"])),
        ],
    ))
    .unwrap()
    .ids[0];
    move_all(&personal, &shared, &[("tasks", t)]);
    now(shared.update(
        "tasks",
        t,
        [
            ("status", Value::clear()),
            ("tags", Value::remove(["docs"])),
        ],
    ))
    .unwrap();

    move_all(&shared, &personal, &[("tasks", t)]);

    let task = read(&personal, "tasks", t);
    assert_eq!(task.get::<&str>("title").unwrap(), Some("first"));
    assert_eq!(task.get::<&str>("status").unwrap(), None, "stays cleared");
    let tags = task.get::<&[Value]>("tags").unwrap().unwrap();
    assert_eq!(tags, [Value::from("release")], "stays removed");
    let moved = move_all(&personal, &shared, &[("tasks", t)]);
    assert!(moved.conflicts.is_empty(), "{:?}", moved.conflicts);
}
