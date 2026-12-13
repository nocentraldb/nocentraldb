//! An app that opens the database with an older lock (NOC-719). RFC 0005
//! accepts it "as an old client": what it does not know stays in the
//! database as parked data, and "an old client cannot read, query or index
//! data in fields it does not know". The view, folded by the newer lock,
//! rebuilds by the older one in the background (NOC-156), and the app
//! reads the old view meanwhile, but only the fields of its own lock.
//!
//! These tests open the database without starting the rebuild: the read
//! then meets the view folded by the newer lock every time, not only in a
//! race with the rebuild.

use ncdb_core::receive::Checks;

use crate::db::Db;
use crate::{ErrorCode, ObjectId, OpenOptions, SpaceId, Value};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the SDK never waits on the device"),
    }
}

/// [`LOCK`] one version on, with a text `note` on tasks.
fn with_note() -> String {
    let title = r#""title": { "rule": 1, "since": 1, "type": "ncdb/string" }"#;
    assert!(LOCK.contains(title), "the test lock has tasks.title");
    let version = r#""version": 4"#;
    assert!(
        LOCK.contains(version),
        "the test lock is at model version 4"
    );
    LOCK.replacen(
        title,
        &format!(r#"{title}, "note": {{ "rule": 1, "since": 5, "type": "ncdb/string" }}"#),
        1,
    )
    .replacen(version, r#""version": 5"#, 1)
}

/// A directory of its own under the system's temporary directory, removed
/// with everything in it when dropped.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new() -> Dir {
        let id: String = ncdb_core::ids::ObjectId::random()
            .0
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Dir(std::env::temp_dir().join(format!("ncdb-older-lock-{id}")))
    }

    fn options(&self, lock: &str) -> OpenOptions {
        OpenOptions::new(lock)
            .path(self.0.join("data"))
            .key_file(self.0.join("member.key"))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A task with a note, written under the newer lock, in a database the
/// older lock then opens without starting the rebuild.
fn older_lock_over_a_note() -> (Dir, Db, SpaceId, ObjectId) {
    let dir = Dir::new();
    let (space, id) = {
        let db = now(Db::open(dir.options(&with_note()))).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let written = now(space.write(|tx| {
            tx.create(
                "tasks",
                [
                    ("title", Value::from("from the newer lock")),
                    ("priority", Value::from(2)),
                    ("note", Value::from("a field the older lock does not know")),
                ],
            )?;
            Ok(())
        }))
        .unwrap();
        (space.id(), written.ids[0])
    };
    let db = Db::open_without_rebuild(dir.options(LOCK)).unwrap();
    assert!(
        db.view().current().rebuild.is_some(),
        "the view folded by the newer lock waits for its rebuild"
    );
    (dir, db, space, id)
}

#[test]
fn a_get_under_an_older_lock_gives_no_field_the_lock_does_not_know() {
    let (_dir, db, space, id) = older_lock_over_a_note();

    let space = now(db.spaces().get(space)).unwrap();
    let read = now(space.get("tasks", id)).unwrap().unwrap();

    assert_eq!(
        read.get::<&str>("title").unwrap(),
        Some("from the newer lock")
    );
    let unknown = read.get::<&str>("note").unwrap_err();
    assert_eq!(unknown.code(), ErrorCode::NotFound);
}

#[test]
fn a_find_under_an_older_lock_gives_no_field_the_lock_does_not_know() {
    let (_dir, db, _space, id) = older_lock_over_a_note();

    let page = now(db.find(db.index("tasks", "byPriority").unwrap())).unwrap();

    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id(), id);
    let unknown = page.items[0].get::<&str>("note").unwrap_err();
    assert_eq!(unknown.code(), ErrorCode::NotFound);
}

#[test]
fn an_index_only_a_newer_lock_declares_is_not_found_under_an_older_lock() {
    let (dir, db, _space, _id) = older_lock_over_a_note();
    drop(db);
    let indexed = with_note().replacen(
        r#""byPriority":"#,
        r#""byNote": { "equal": 0, "fields": [{ "direction": "asc", "field": "note" }], "since": 6 }, "byPriority":"#,
        1,
    )
    .replacen(r#""version": 5"#, r#""version": 6"#, 1);
    drop(now(Db::open(dir.options(&indexed))).unwrap());
    let db = Db::open_without_rebuild(dir.options(LOCK)).unwrap();

    let unknown = db.index("tasks", "byNote").unwrap_err();

    assert_eq!(unknown.code(), ErrorCode::NotFound);
}

#[test]
fn a_write_under_an_older_lock_names_that_lock_as_its_writer() {
    let (_dir, db, space, _id) = older_lock_over_a_note();
    let space = now(db.spaces().get(space)).unwrap();

    let written = now(space.write(|tx| {
        tx.create("tasks", [("title", Value::from("from the older lock"))])?;
        Ok(())
    }))
    .unwrap();

    // RFC 0002, "The writer's model": the core writes key 64 "from the
    // `model.lock.json` it opened the database with", here version 4,
    // not the version 5 the view still serves while it rebuilds.
    let inner = db.lock();
    let log = inner.view.log(space.id().0).unwrap();
    let change = log
        .change(written.change.0, &mut inner.view.stored_frames())
        .unwrap();
    let payload = inner.spaces[&space.id().0]
        .checks
        .open(&change)
        .expect("the member opens its own change");
    let lock = ncdb_core::model_lock::ModelLock::from_json(LOCK).unwrap();
    assert_eq!(
        payload.writer_model(),
        Some(Ok(ncdb_core::change::WriterModel {
            id: lock.model.id.0,
            version: lock.model.version,
        }))
    );
}

/// [`LOCK`] one version on, with a third option `shipped` on tasks.status.
fn with_shipped() -> String {
    let options = r#""options": ["open", "done"]"#;
    assert!(LOCK.contains(options), "the test lock has tasks.status");
    LOCK.replacen(options, r#""options": ["open", "done", "shipped"]"#, 1)
        .replacen(r#""version": 4"#, r#""version": 5"#, 1)
}

#[test]
fn an_option_the_older_lock_does_not_list_reads_during_the_rebuild_as_after_it() {
    // RFC 0005, "What old clients do", point 3: the older lock does not
    // list `shipped`, so it reads it as an unknown option, while the view
    // the newer lock folded still serves as well as after the rebuild
    // (NOC-944).
    let dir = Dir::new();
    let (space, id) = {
        let db = now(Db::open(dir.options(&with_shipped()))).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let written = now(space.write(|tx| {
            tx.create(
                "tasks",
                [
                    ("title", Value::from("shipped by the newer lock")),
                    ("status", Value::from("shipped")),
                ],
            )?;
            Ok(())
        }))
        .unwrap();
        (space.id(), written.ids[0])
    };
    let db = Db::open_without_rebuild(dir.options(LOCK)).unwrap();
    assert!(db.view().current().rebuild.is_some());
    let status = |db: &Db| {
        let space = now(db.spaces().get(space)).unwrap();
        let read = now(space.get("tasks", id)).unwrap().unwrap();
        read.get::<&str>("status").unwrap().map(str::to_owned)
    };

    let during = status(&db);
    {
        let mut inner = db.lock();
        while inner.view.rebuild_step(usize::MAX).unwrap().is_some() {}
        inner.model = std::sync::Arc::new(crate::account::app_model(&inner.view.read_model()));
    }
    let after = status(&db);

    assert_eq!(after, None, "after the rebuild the option reads as unknown");
    assert_eq!(during, after);
}
