//! The view's own report, `db.view()` (RFC 0009, "Sync and status";
//! RFC 0006, "What a rebuild costs"; the names the owner decided on
//! NOC-227): whether a rebuild of the view runs, and how far it is, in
//! frames of the log. `nc.open` resolves before a rebuild ends; the app
//! reads the old view meanwhile, and the SDK runs the rebuild's pages in
//! the background until it swaps the new view in.

mod support;

use nocentraldb::{Db, ErrorCode, ObjectId, OpenOptions, SpaceId, Value};
use support::{LOCK, TempDir, now, ready, rebuilt};

/// The database's file in the directory `data`, and its write-ahead log,
/// which the last connection to close removes.
const WAL: &str = "nocentraldb.sqlite-wal";

fn options(dir: &TempDir, lock: &str) -> OpenOptions {
    OpenOptions::new(lock)
        .path(dir.join("data"))
        .key_file(dir.join("member.key"))
}

/// [`LOCK`] one version on, with a text `note` on projects.
fn with_note() -> String {
    let name = r#""name": { "rule": 1, "since": 1, "type": "ncdb/string" }"#;
    LOCK.replacen(
        name,
        &format!(r#"{name}, "note": {{ "rule": 1, "since": 2, "type": "ncdb/string" }}"#),
        1,
    )
    .replacen(r#""version": 1"#, r#""version": 2"#, 1)
}

/// Writes 1,000 projects into a new space of the database in `dir`, under
/// [`with_note`], so that reopening it under [`LOCK`] rebuilds the view in
/// several pages. Gives the space and the first project.
fn thousand_projects(dir: &TempDir) -> (SpaceId, ObjectId) {
    let db = now(Db::open(options(dir, &with_note()))).unwrap();
    let space = now(db.spaces().create()).unwrap();
    let mut first = None;
    for n in 0..1000 {
        let written = now(space.write(|tx| {
            tx.create("projects", [("name", Value::from(format!("p{n}")))])?;
            Ok(())
        }))
        .unwrap();
        first.get_or_insert(written.ids[0]);
    }
    (space.id(), first.unwrap())
}

#[test]
fn a_database_whose_view_fits_its_lock_runs_no_rebuild() {
    let db = support::open();

    let status = db.view().current();

    assert_eq!(status.rebuild, None);
}

#[test]
fn a_rollback_rebuilds_the_view_in_the_background_and_reports_how_far_it_is() {
    let dir = TempDir::new("view-rebuild");
    let (space, projects) = {
        let db = now(Db::open(options(&dir, &with_note()))).unwrap();
        let space = now(db.spaces().create()).unwrap();
        let mut projects = Vec::new();
        for n in 0..40 {
            let written = now(space.write(|tx| {
                tx.create(
                    "projects",
                    [
                        ("name", Value::from(format!("p{n}"))),
                        ("note", Value::from("kept")),
                    ],
                )?;
                Ok(())
            }))
            .unwrap();
            projects.push(written.ids[0]);
        }
        (space.id(), projects)
    };

    let db = now(Db::open(options(&dir, LOCK))).unwrap();
    let mut follow = db.view().subscribe();
    let first = ready(&mut follow).expect("the stream yields at once");
    let seen = rebuilt(&db);

    for status in std::iter::once(&first).chain(&seen) {
        if let Some(progress) = status.rebuild {
            assert!(progress.folded <= progress.total, "{status:?}");
            assert!(progress.total >= 40, "{status:?}");
        }
    }
    assert_eq!(seen.last().unwrap().rebuild, None);
    // The rebuilt view folds by the older model: the note is parked.
    let atlas = now(db.spaces().get(space)).unwrap();
    let read = now(atlas.get("projects", projects[0])).unwrap().unwrap();
    assert_eq!(read.get::<&str>("name").unwrap(), Some("p0"));
    let unknown = read.get::<&str>("note").unwrap_err();
    assert_eq!(unknown.code(), ErrorCode::NotFound);
}

/// Dropping the last handle while a rebuild runs closes the database
/// before the drop returns (NOC-893): the rebuild thread stops and lets go
/// of it, so a reopen of the same directory at once finds the file free.
#[test]
fn a_database_dropped_during_a_rebuild_is_closed_when_the_drop_returns() {
    let dir = TempDir::new("view-rebuild-drop");
    thousand_projects(&dir);
    let wal = dir.join("data").join(WAL);
    for round in 0..5 {
        let db = now(Db::open(options(&dir, LOCK)))
            .unwrap_or_else(|error| panic!("round {round}: the reopen failed: {error}"));
        assert!(
            db.view().current().rebuild.is_some(),
            "round {round}: no rebuild runs"
        );
        // The rebuild thread is folding a page when the app drops the
        // database. Reading the status here would wait for the rebuild's
        // lock, so the test only lets it start.
        std::thread::sleep(std::time::Duration::from_millis(20));
        drop(db);
        assert!(
            !wal.exists(),
            "round {round}: the database is still open after its drop"
        );
    }
}

/// The rebuild holds the database's lock for one page at a time, so a read
/// made while it runs gets the lock between two pages and returns before
/// the rebuild ends (NOC-895).
#[test]
fn a_read_during_a_rebuild_of_several_pages_returns_before_the_rebuild_ends() {
    let dir = TempDir::new("view-rebuild-read");
    let (space, first) = thousand_projects(&dir);

    let db = now(Db::open(options(&dir, LOCK))).unwrap();
    // Wait until the rebuild thread has folded its first page, with no fixed
    // sleep that a fast build could outrun: each look at the status waits
    // for one page at most. The test sleeps between looks, so that it does
    // not take the lock back from the rebuild thread itself.
    loop {
        let status = db.view().current();
        let progress = status
            .rebuild
            .expect("the status waited for the whole rebuild");
        if progress.folded > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let atlas = now(db.spaces().get(space)).unwrap();
    let read = now(atlas.get("projects", first)).unwrap().unwrap();

    assert_eq!(read.get::<&str>("name").unwrap(), Some("p0"));
    assert!(
        db.view().current().rebuild.is_some(),
        "the read waited for the whole rebuild"
    );
}
