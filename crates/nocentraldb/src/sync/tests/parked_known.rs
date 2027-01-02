//! A field another handle parked, which this handle's lock knows
//! (NOC-1122). A handle opened with an older lock folds a change that
//! carries a field only a newer lock has, and parks it as an unknown
//! field, while a handle with the newer lock has already added the field
//! to the view beside it. The migration that folds such operations ran
//! before the change arrived, so before NOC-1122 the field stayed unset
//! for every later open with the newer lock. Each open with checks now
//! folds what its lock knows, so the next open with the newer lock reads
//! it, also in a database the older handle hurt before the fix.

use super::beside_write::add;
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::keys::{Keys, Secrets};
use crate::space::Space;
use crate::status::ParkReason;
use crate::value::Value;

const ME: Who = 1;
const TITLE: &str = r#""title": { "rule": 1, "since": 1, "type": "ncdb/string" },"#;

/// [`LOCK`] one version on, with a text `note` on tasks: additive.
fn with_note() -> String {
    assert!(LOCK.contains(TITLE) && LOCK.contains(r#""version": 4"#));
    LOCK.replacen(
        TITLE,
        &format!(r#"{TITLE} "note": {{ "rule": 1, "since": 5, "type": "ncdb/string" }},"#),
        1,
    )
    .replacen(r#""version": 4"#, r#""version": 5"#, 1)
}

/// The database of `ME` at `dir`, opened with `lock`, syncing with `url`
/// when one is given.
async fn open_at(dir: &TempDir, url: Option<&str>, lock: &str) -> Db {
    let key_file = dir.0.join("member.key");
    if !key_file.exists() {
        let keys = Keys::of_account(Secrets::new([ME; 32], [ME ^ 0x80; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = OpenOptions::new(lock)
        .path(dir.0.join("data"))
        .key_file(key_file);
    let options = match url {
        Some(url) => options.relay(url),
        None => options,
    };
    Db::open(options).await.expect("the lock opens")
}

async fn note(space: &Space, id: crate::ObjectId) -> Option<String> {
    let task = space.get("tasks", id).await.unwrap().expect("the task");
    task.get::<&str>("note").unwrap().map(str::to_owned)
}

/// A relay, the member's directory, a space in it, and another member
/// with the newer lock who writes into the space.
struct Setup {
    _relay: LocalRelay,
    dir: TempDir,
    space: crate::SpaceId,
    theirs: Space,
    other: Db,
}

impl Setup {
    async fn new() -> Setup {
        let relay = LocalRelay::start().await;
        let dir = TempDir::new();
        let older = open_at(&dir, Some(&relay.url()), LOCK).await;
        let space = older.spaces().create().await.unwrap();
        let other = Db::open(
            OpenOptions::new(&with_note())
                .in_memory()
                .relay(&relay.url()),
        )
        .await
        .unwrap();
        let theirs = add(&space, &other).await;
        synced(&older).await;
        Setup {
            dir,
            space: space.id(),
            theirs,
            other,
            _relay: relay,
        }
    }

    /// The older handle syncs and folds the other member's task with a
    /// note, while a handle with the newer lock is open beside it. Returns
    /// the task, with both handles closed.
    async fn parked_beside(&self, title: &str) -> crate::ObjectId {
        let url = self._relay.url();
        let older = open_at(&self.dir, Some(&url), LOCK).await;
        // After an open with the newer lock, the older lock rebuilds the
        // view in the background (NOC-156). The newer handle's open below
        // drops the staging tables of a rebuild still running, which then
        // stops until the older handle's next open, and the older handle
        // folds by the tables that still serve, the newer lock's: the note
        // would not park.
        eventually("the older handle's rebuild ends", || {
            older.view().current().rebuild.is_none()
        })
        .await;
        let newer = open_at(&self.dir, None, &with_note()).await;
        let id = self
            .theirs
            .write(|tx| {
                tx.create(
                    "tasks",
                    [("title", Value::from(title)), ("note", Value::from(title))],
                )?;
                Ok(())
            })
            .await
            .unwrap()
            .ids[0];
        synced(&self.other).await;
        let in_older = handle(&older, self.space.0);
        eventually("the older handle folds the task", || {
            now(in_older.get("tasks", id)).unwrap().is_some()
        })
        .await;
        let parked = in_older.status().current().parked;
        assert!(
            parked.get(&ParkReason::UnknownField).copied() >= Some(1),
            "the older handle parks the note: {parked:?}"
        );
        drop(newer);
        drop(older);
        id
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_open_with_the_newer_lock_folds_the_note_the_older_handle_parked() {
    let setup = Setup::new().await;
    let id = setup.parked_beside("first").await;

    let newer = open_at(&setup.dir, None, &with_note()).await;
    let in_newer = handle(&newer, setup.space.0);
    assert_eq!(note(&in_newer, id).await.as_deref(), Some("first"));
    assert!(
        !in_newer
            .status()
            .current()
            .parked
            .contains_key(&ParkReason::UnknownField),
        "nothing stays parked"
    );
}

/// After an open that folded what was parked, the older handle parks a
/// second note beside the newer one: the open after that folds it too.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_parked_after_an_open_that_folded_the_last_one_is_folded_by_the_next_open() {
    let setup = Setup::new().await;
    let first = setup.parked_beside("first").await;
    drop(open_at(&setup.dir, None, &with_note()).await);
    let second = setup.parked_beside("second").await;

    let newer = open_at(&setup.dir, None, &with_note()).await;
    let in_newer = handle(&newer, setup.space.0);
    assert_eq!(note(&in_newer, first).await.as_deref(), Some("first"));
    assert_eq!(note(&in_newer, second).await.as_deref(), Some("second"));
}

/// The database file at `dir`.
fn file(dir: &TempDir) -> rusqlite::Connection {
    rusqlite::Connection::open(dir.0.join("data").join("nocentraldb.sqlite")).unwrap()
}

/// A change that the older handle folds late, keeping its old position in
/// the log: while it waited, rejected for a key or a membership that had
/// not arrived, an open with the newer lock found nothing parked as
/// unknown. Set up here by putting the change back as the wait left it
/// for that open, and folded again afterwards, as the older handle's late
/// fold leaves it: the next open with the newer lock still folds the note.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_parked_by_a_late_fold_at_an_old_position_is_folded_by_the_next_open() {
    let setup = Setup::new().await;
    let id = setup.parked_beside("late").await;
    let (space, change, parked): (Vec<u8>, Vec<u8>, Vec<(i64, String)>) = {
        let conn = file(&setup.dir);
        let (space, change): (Vec<u8>, Vec<u8>) = conn
            .query_row(
                "SELECT space_id, change_id FROM parked WHERE reason = 'unknown_field'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let mut rows = conn
            .prepare("SELECT position, reason FROM parked WHERE space_id = ?1 AND change_id = ?2")
            .unwrap();
        let parked = rows
            .query_map(rusqlite::params![space, change], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        conn.execute(
            "DELETE FROM parked WHERE space_id = ?1 AND change_id = ?2",
            rusqlite::params![space, change],
        )
        .unwrap();
        conn.execute(
            "UPDATE log SET state = 'rejected', reason = 'no_key' WHERE space_id = ?1 AND change_id = ?2",
            rusqlite::params![space, change],
        )
        .unwrap();
        (space, change, parked)
    };
    // The newer lock opens while the change waits: nothing is parked.
    drop(open_at(&setup.dir, None, &with_note()).await);
    {
        let conn = file(&setup.dir);
        conn.execute(
            "UPDATE log SET state = 'folded', reason = NULL WHERE space_id = ?1 AND change_id = ?2",
            rusqlite::params![space, change],
        )
        .unwrap();
        for (position, reason) in &parked {
            conn.execute(
                "INSERT INTO parked (space_id, change_id, position, reason) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![space, change, position, reason],
            )
            .unwrap();
        }
    }

    let newer = open_at(&setup.dir, None, &with_note()).await;
    assert_eq!(
        note(&handle(&newer, setup.space.0), id).await.as_deref(),
        Some("late")
    );
}
