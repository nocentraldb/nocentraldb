//! Two handles on one native database directory, under one member, each
//! open before the other writes, writing in turn (NOC-1080). A handle took
//! the member's next sequence, heads and clock from the log it loaded at
//! open, so its next change reused a sequence the other handle had written:
//! an equivocation (RFC 0002), which `space.status().equivocations`
//! reports. Now each change takes its own sequence, in one process and in
//! two, and a space one handle created is written by the other at once.

mod support;

use nocentraldb::{Db, ObjectId, OpenOptions, SpaceId, Value};
use support::{LOCK, TempDir, now};

fn options(dir: &TempDir) -> OpenOptions {
    OpenOptions::new(LOCK)
        .path(dir.join("data"))
        .key_file(dir.join("member.key"))
}

fn create_project(db: &Db, space: SpaceId, name: &str) -> ObjectId {
    let space = now(db.spaces().get(space)).unwrap();
    let written = now(space.write(|tx| {
        tx.create("projects", vec![("name", Value::from(name))])?;
        Ok(())
    }))
    .unwrap();
    written.ids[0]
}

/// The names of the projects among `ids` that `db` reads, in order.
fn project_names(db: &Db, space: SpaceId, ids: &[ObjectId]) -> Vec<String> {
    let space = now(db.spaces().get(space)).unwrap();
    ids.iter()
        .filter_map(|id| now(space.get("projects", *id)).unwrap())
        .map(|object| object.get::<&str>("name").unwrap().unwrap().to_owned())
        .collect()
}

#[test]
fn two_handles_that_write_in_turn_give_each_change_its_own_sequence() {
    let dir = TempDir::new("two-handles");
    let a = now(Db::open(options(&dir))).unwrap();
    let space = now(a.spaces().create()).unwrap().id();
    let first = create_project(&a, space, "first, by A");

    let b = now(Db::open(options(&dir))).unwrap();
    let second = create_project(&a, space, "second, by A");
    let third = create_project(&b, space, "third, by B");
    let ids = [first, second, third];

    let a_sees = project_names(&a, space, &ids);
    let b_sees = project_names(&b, space, &ids);
    let a_status = now(a.spaces().get(space)).unwrap().status().current();
    let b_status = now(b.spaces().get(space)).unwrap().status().current();
    drop(a);
    drop(b);

    let c = now(Db::open(options(&dir))).unwrap();
    let c_sees = project_names(&c, space, &ids);
    let c_status = now(c.spaces().get(space)).unwrap().status().current();
    eprintln!(
        "A sees {a_sees:?}, equivocations {:?}",
        a_status.equivocations
    );
    eprintln!(
        "B sees {b_sees:?}, equivocations {:?}",
        b_status.equivocations
    );
    eprintln!(
        "reopened sees {c_sees:?}, equivocations {:?}",
        c_status.equivocations
    );
    assert_eq!(
        c_sees,
        ["first, by A", "second, by A", "third, by B"],
        "every change is kept"
    );
    assert!(
        c_status.equivocations.is_empty(),
        "no two changes of the member share a sequence: {:?}",
        c_status.equivocations
    );
}

fn rename(db: &Db, space: SpaceId, id: ObjectId, name: &str) {
    let space = now(db.spaces().get(space)).unwrap();
    now(space.write(|tx| tx.update("projects", id, [("name", Value::from(name))]))).unwrap();
}

#[test]
fn the_later_of_two_handles_renames_last_and_its_name_stays() {
    let dir = TempDir::new("two-handles-rename");
    let a = now(Db::open(options(&dir))).unwrap();
    let space = now(a.spaces().create()).unwrap().id();
    let id = create_project(&a, space, "created by A");

    let b = now(Db::open(options(&dir))).unwrap();
    rename(&a, space, id, "renamed by A");
    std::thread::sleep(std::time::Duration::from_millis(5));
    rename(&b, space, id, "renamed by B, later");

    let a_sees = project_names(&a, space, &[id]);
    let b_sees = project_names(&b, space, &[id]);
    drop(a);
    drop(b);
    let c = now(Db::open(options(&dir))).unwrap();
    let c_sees = project_names(&c, space, &[id]);
    let c_status = now(c.spaces().get(space)).unwrap().status().current();
    eprintln!(
        "A sees {a_sees:?}, B sees {b_sees:?}, reopened sees {c_sees:?}, equivocations {}",
        c_status.equivocations.len()
    );
    assert_eq!(c_sees, ["renamed by B, later"]);
}

#[test]
fn a_space_created_by_one_handle_is_written_by_the_other() {
    let dir = TempDir::new("two-handles-new-space");
    let a = now(Db::open(options(&dir))).unwrap();
    let b = now(Db::open(options(&dir))).unwrap();
    let space = now(a.spaces().create()).unwrap().id();
    create_project(&a, space, "by A");

    let got = now(b.spaces().get(space));
    eprintln!(
        "B gets A's new space: {:?}",
        got.as_ref().map(|s| s.id()).map_err(|e| e.code())
    );
    let written = got.map(|s| {
        now(s.write(|tx| {
            tx.create("projects", vec![("name", Value::from("by B"))])?;
            Ok(())
        }))
        .map(|w| w.ids[0])
        .map_err(|e| e.code())
    });
    eprintln!("B writes into it: {written:?}");
    assert!(
        matches!(written, Ok(Ok(_))),
        "the other handle writes into the new space"
    );
}

/// The child process of
/// [`two_overlapping_processes_give_each_change_its_own_sequence`]: opens the
/// database, says so, waits for the word, writes one project and exits.
/// Run on its own, without the child's environment, it does nothing.
#[test]
fn child_process_writes_one_project() {
    let Ok(dir) = std::env::var("NOC1080_DIR") else {
        return;
    };
    let space: SpaceId = std::env::var("NOC1080_SPACE").unwrap().parse().unwrap();
    let dir = std::path::PathBuf::from(dir);
    let db = now(Db::open(
        OpenOptions::new(LOCK)
            .path(dir.join("data"))
            .key_file(dir.join("member.key")),
    ))
    .unwrap();
    std::fs::write(dir.join("ready"), b"").unwrap();
    while !dir.join("go").exists() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let id = create_project(&db, space, "by the child");
    std::fs::write(dir.join("child-id"), id.to_string()).unwrap();
}

#[test]
fn two_overlapping_processes_give_each_change_its_own_sequence() {
    let dir = TempDir::new("two-processes");
    let a = now(Db::open(options(&dir))).unwrap();
    let space = now(a.spaces().create()).unwrap().id();
    let first = create_project(&a, space, "first, by the parent");

    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_process_writes_one_project", "--quiet"])
        .env("NOC1080_DIR", &dir.0)
        .env("NOC1080_SPACE", space.to_string())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    while !dir.join("ready").exists() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let second = create_project(&a, space, "second, by the parent");
    std::fs::write(dir.join("go"), b"").unwrap();
    assert!(child.wait().unwrap().success());
    let by_child: ObjectId = std::fs::read_to_string(dir.join("child-id"))
        .unwrap()
        .parse()
        .unwrap();
    let third = create_project(&a, space, "third, by the parent");
    drop(a);

    let c = now(Db::open(options(&dir))).unwrap();
    let ids = [first, second, by_child, third];
    let c_sees = project_names(&c, space, &ids);
    let c_status = now(c.spaces().get(space)).unwrap().status().current();
    eprintln!(
        "reopened sees {c_sees:?}, equivocations {}",
        c_status.equivocations.len()
    );
    assert_eq!(c_sees.len(), 4, "every change is kept");
    assert!(
        c_status.equivocations.is_empty(),
        "no two changes of the member share a sequence: {} changes in equivocations",
        c_status.equivocations.len()
    );
}

/// The equivocations a reopened database reports in `space`.
fn equivocations_after_reopen(dir: &TempDir, space: SpaceId) -> usize {
    let db = now(Db::open(options(dir))).unwrap();
    let status = now(db.spaces().get(space)).unwrap().status().current();
    status.equivocations.len()
}

/// nexus-flow's first sequence: A opens; B opens, writes and closes; A
/// writes.
#[test]
fn a_handle_writes_after_another_opened_wrote_and_closed_beside_it() {
    let dir = TempDir::new("two-handles-closed");
    let a = now(Db::open(options(&dir))).unwrap();
    let space = now(a.spaces().create()).unwrap().id();
    let b = now(Db::open(options(&dir))).unwrap();
    let by_b = create_project(&b, space, "by B");
    drop(b);
    let by_a = create_project(&a, space, "by A");
    drop(a);

    assert_eq!(equivocations_after_reopen(&dir, space), 0);
    let c = now(Db::open(options(&dir))).unwrap();
    assert_eq!(project_names(&c, space, &[by_b, by_a]), ["by B", "by A"]);
}

/// nexus-flow's second sequence: A writes; B opens and writes; A writes
/// again.
#[test]
fn a_handle_writes_again_after_another_opened_and_wrote() {
    let dir = TempDir::new("two-handles-again");
    let a = now(Db::open(options(&dir))).unwrap();
    let space = now(a.spaces().create()).unwrap().id();
    let first = create_project(&a, space, "first by A");
    let b = now(Db::open(options(&dir))).unwrap();
    let by_b = create_project(&b, space, "by B");
    let again = create_project(&a, space, "again by A");
    drop(a);
    drop(b);

    assert_eq!(equivocations_after_reopen(&dir, space), 0);
    let c = now(Db::open(options(&dir))).unwrap();
    assert_eq!(
        project_names(&c, space, &[first, by_b, again]),
        ["first by A", "by B", "again by A"]
    );
}
