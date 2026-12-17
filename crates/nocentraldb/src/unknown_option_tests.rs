//! A choice, or a set of choices, that holds an option the reader's lock
//! does not list (NOC-940). RFC 0005, "What old clients do", point 3: "An
//! unknown option is kept as written. A choice, or a set of choices,
//! holding an option the old lock does not list keeps the raw value; the
//! app reads it as an unknown option (RFC 0004)."
//!
//! A newer lock adds the option `shipped` to `tasks.status` and to the set
//! of choices `tasks.labels`; a task written under it is read under the
//! older lock, which lists neither.

use crate::db::Db;
use crate::{Choice, ObjectId, OpenOptions, SpaceId, Value};

const LOCK: &str = include_str!("../tests/model/model.lock.json");

pub(crate) fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the SDK never waits on the device"),
    }
}

/// [`LOCK`] at version 5, with a set of choices `labels` on tasks, of the
/// options `bug` and `docs`.
pub(crate) fn older() -> String {
    let title = r#""title": { "rule": 1, "since": 1, "type": "ncdb/string" }"#;
    let version = r#""version": 4"#;
    assert!(LOCK.contains(title) && LOCK.contains(version));
    let labels = r#""labels": { "of": { "options": ["bug", "docs"], "type": "ncdb/choice" }, "rule": 1, "since": 5, "type": "ncdb/set" }"#;
    LOCK.replacen(title, &format!("{title}, {labels}"), 1)
        .replacen(version, r#""version": 5"#, 1)
}

/// [`older`] at version 6, with the option `shipped` appended to
/// `tasks.status` and to `tasks.labels`.
pub(crate) fn newer() -> String {
    let lock = older();
    let status = r#""options": ["open", "done"]"#;
    let labels = r#""options": ["bug", "docs"]"#;
    assert!(lock.contains(status) && lock.contains(labels));
    lock.replacen(status, r#""options": ["open", "done", "shipped"]"#, 1)
        .replacen(labels, r#""options": ["bug", "docs", "shipped"]"#, 1)
        .replacen(r#""version": 5"#, r#""version": 6"#, 1)
}

/// A directory of its own under the system's temporary directory, removed
/// with everything in it when dropped.
pub(crate) struct Dir(std::path::PathBuf);

impl Dir {
    pub(crate) fn new() -> Dir {
        let id: String = ncdb_core::ids::ObjectId::random()
            .0
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Dir(std::env::temp_dir().join(format!("ncdb-unknown-option-{id}")))
    }

    pub(crate) fn options(&self, lock: &str) -> OpenOptions {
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

/// A task of status `shipped` and labels `bug` and `shipped`, written under
/// the newer lock, in a database the older lock then opens and rebuilds
/// its view by.
pub(crate) fn older_lock_over_shipped() -> (Dir, Db, SpaceId, ObjectId) {
    let dir = Dir::new();
    let (space, id) = {
        let db = now(Db::open(dir.options(&newer()))).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let written = now(space.write(|tx| {
            tx.create(
                "tasks",
                [
                    ("title", Value::from("from the newer lock")),
                    ("status", Value::from("shipped")),
                    ("labels", Value::add(["bug", "shipped"])),
                ],
            )?;
            Ok(())
        }))
        .unwrap();
        (space.id(), written.ids[0])
    };
    let db = rebuilt(dir.options(&older()));
    (dir, db, space, id)
}

/// The database `options` opens, once the view's rebuild by its lock ended.
fn rebuilt(options: OpenOptions) -> Db {
    let db = now(Db::open(options)).unwrap();
    for _ in 0..500 {
        if db.view().current().rebuild.is_none() {
            return db;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the rebuild did not end");
}

#[test]
fn an_unknown_option_survives_a_write_under_the_older_lock_and_reads_after_the_upgrade() {
    let (dir, db, space, id) = older_lock_over_shipped();
    let older_space = now(db.spaces().get(space)).unwrap();
    now(older_space.write(|tx| {
        tx.update(
            "tasks",
            id,
            [("title", Value::from("edited by the older lock"))],
        )?;
        Ok(())
    }))
    .unwrap();
    drop(older_space);
    drop(db);

    let db = rebuilt(dir.options(&newer()));
    let space = now(db.spaces().get(space)).unwrap();
    let read = now(space.get("tasks", id)).unwrap().unwrap();

    assert_eq!(
        read.get::<&str>("title").unwrap(),
        Some("edited by the older lock")
    );
    assert_eq!(read.get::<&str>("status").unwrap(), Some("shipped"));
    assert_eq!(
        read.get::<&[Value]>("labels").unwrap(),
        Some([Value::from("bug"), Value::from("shipped")].as_slice())
    );
}

/// A read as text or as a list stays as it was before [`Choice`] (RFC 0009,
/// "The Rust SDK"; NOC-943): the choice reads unset and the set leaves the
/// option out, so no reader of 0.5 breaks.
#[test]
fn a_read_as_text_or_as_a_list_leaves_an_unknown_option_out() {
    let (_dir, db, space, id) = older_lock_over_shipped();
    let space = now(db.spaces().get(space)).unwrap();
    let read = now(space.get("tasks", id)).unwrap().unwrap();

    assert_eq!(read.get::<&str>("status").unwrap(), None);
    assert_eq!(
        read.get::<&[Value]>("labels").unwrap(),
        Some([Value::from("bug")].as_slice())
    );
}

/// `get::<Choice>` reads an option the lock does not list as
/// `Choice::Unknown`, kept as written (RFC 0009, "The Rust SDK"; NOC-943).
#[test]
fn a_choice_reads_an_option_the_lock_does_not_list_as_unknown() {
    let (_dir, db, space, id) = older_lock_over_shipped();
    let space = now(db.spaces().get(space)).unwrap();
    let read = now(space.get("tasks", id)).unwrap().unwrap();

    assert_eq!(
        read.get::<Choice>("status").unwrap(),
        Some(Choice::Unknown("shipped".into()))
    );
}

/// `get::<Vec<Choice>>` reads a set of choices with each option the lock
/// does not list as `Choice::Unknown`, among the known ones, in the order
/// of their canonical bytes (RFC 0009, "The Rust SDK"; NOC-943).
#[test]
fn a_set_of_choices_reads_an_option_the_lock_does_not_list_as_unknown() {
    let (_dir, db, space, id) = older_lock_over_shipped();
    let space = now(db.spaces().get(space)).unwrap();
    let read = now(space.get("tasks", id)).unwrap().unwrap();

    assert_eq!(
        read.get::<Vec<Choice>>("labels").unwrap(),
        Some(vec![
            Choice::Known("bug".into()),
            Choice::Unknown("shipped".into())
        ])
    );
}

/// Under the newer lock, which lists `shipped`, the same object reads every
/// option as `Choice::Known`.
#[test]
fn a_choice_the_lock_lists_reads_as_known() {
    let (dir, db, space, id) = older_lock_over_shipped();
    drop(db);
    let db = rebuilt(dir.options(&newer()));
    let space = now(db.spaces().get(space)).unwrap();
    let read = now(space.get("tasks", id)).unwrap().unwrap();

    assert_eq!(
        read.get::<Choice>("status").unwrap(),
        Some(Choice::Known("shipped".into()))
    );
    assert_eq!(
        read.get::<Vec<Choice>>("labels").unwrap(),
        Some(vec![
            Choice::Known("bug".into()),
            Choice::Known("shipped".into())
        ])
    );
}

/// While the view still rebuilds by the older lock, a choice and a set of
/// choices read an option that lock does not list as `Choice::Unknown`, as
/// after the rebuild (NOC-944, NOC-943).
#[test]
fn a_choice_reads_an_unlisted_option_during_the_rebuild_as_after_it() {
    let dir = Dir::new();
    let (space, id) = {
        let db = now(Db::open(dir.options(&newer()))).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let written = now(space.write(|tx| {
            tx.create(
                "tasks",
                [
                    ("status", Value::from("shipped")),
                    ("labels", Value::add(["bug", "shipped"])),
                ],
            )?;
            Ok(())
        }))
        .unwrap();
        (space.id(), written.ids[0])
    };
    let db = Db::open_without_rebuild(dir.options(&older())).unwrap();
    assert!(db.view().current().rebuild.is_some());
    let read = |db: &Db| {
        let space = now(db.spaces().get(space)).unwrap();
        let object = now(space.get("tasks", id)).unwrap().unwrap();
        (
            object.get::<Choice>("status").unwrap(),
            object.get::<Vec<Choice>>("labels").unwrap(),
        )
    };

    let during = read(&db);
    {
        let mut inner = db.lock();
        while inner.view.rebuild_step(usize::MAX).unwrap().is_some() {}
        inner.model = std::sync::Arc::new(crate::account::app_model(&inner.view.read_model()));
    }
    let after = read(&db);

    let shipped = Choice::Unknown("shipped".into());
    assert_eq!(after.0, Some(shipped.clone()));
    assert_eq!(after.1, Some(vec![Choice::Known("bug".into()), shipped]));
    assert_eq!(during, after);
}
