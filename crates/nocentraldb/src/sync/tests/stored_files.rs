//! A stored file goes up before the change that names it (RFC 0022, "On a
//! member", "Writing", "Pushing when a file waits"; RFC 0009, "Files";
//! NOC-853): the SDK uploads it in parts, commits it, and only then pushes
//! the change, so a member that receives the change can load the file at
//! once. A file the relay refuses waits, the change goes up anyway, and
//! the space's status says so; a file no write sets never goes up.

use std::io::Cursor;

use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::file::FileStore as _;

use super::support::*;
use crate::members::{AddMember, Role};
use crate::value::Value;
use crate::{Db, File, FileMeta, ObjectId};

const A: Who = 1;
const B: Who = 2;

/// The test model with `tasks.original`, a stored file.
fn lock() -> String {
    let lock = LOCK.replacen(
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },"#,
        r#""estimate": { "rule": 1, "since": 1, "type": "ncdb/float" },
        "original": { "rule": 1, "since": 1, "type": "ncdb/file" },"#,
        1,
    );
    assert!(lock.contains(r#""original""#));
    lock
}

/// `len` bytes that differ from chunk to chunk.
fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

fn add(space: &crate::Space, len: usize) -> File {
    now(space.files().add(
        Cursor::new(bytes(len)),
        FileMeta::new(len as u64).media_type("image/jpeg"),
    ))
    .unwrap()
}

/// Whether the relay's store holds `file` of `space` committed.
async fn committed(relay: &LocalRelay, space: crate::SpaceId, file: &File) -> bool {
    let store = SqliteStore::open(&relay.dir.database()).expect("the relay's database opens");
    let mut id = [0; 32];
    data_encoding::HEXLOWER
        .decode_mut(file.id().as_bytes(), &mut id)
        .expect("a file id in hex");
    store
        .stored_file(space.0, ncdb_relay::store::FileId(id))
        .await
        .expect("the relay's store reads")
        .is_some()
}

fn received(b: &Db, space: crate::SpaceId, task: ObjectId) -> bool {
    let Ok(space) = now(b.spaces().get(space)) else {
        return false;
    };
    now(space.get("tasks", task)).unwrap().is_some()
}

async fn share(a: &Db, b: &Db, space: &crate::Space) {
    let writer = AddMember {
        role: Role::Writer,
        fingerprint: None,
    };
    now(space.members().add(&now(b.invitation()), writer)).unwrap();
    synced(a).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_file_is_committed_at_the_relay_before_the_change_that_names_it() {
    let relay = LocalRelay::start().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    // Two parts of 8 MiB and a third.
    let file = add(&space, 17 * 1024 * 1024);
    let waiting = space.status().current().files_waiting;
    assert_eq!(waiting, 0, "a file no write sets does not wait");
    let task = now(space.create("tasks", [("original", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];

    eventually("B receives the task", || received(&b, space.id(), task)).await;
    assert!(
        committed(&relay, space.id(), &file).await,
        "the relay holds the file once the change that names it arrived"
    );
    eventually("nothing waits on A", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert!(!space.status().current().file_quota);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_relay_refuses_for_the_quota_waits_and_its_change_goes_up() {
    let relay = LocalRelay::with_file_bytes(1_000).await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = add(&space, 5_000);
    let task = now(space.create("tasks", [("original", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];

    eventually("B receives the task", || received(&b, space.id(), task)).await;
    eventually("A reports the quota", || {
        space.status().current().file_quota
    })
    .await;
    assert_eq!(space.status().current().files_waiting, 1);
    assert!(!committed(&relay, space.id(), &file).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_no_write_sets_never_goes_up() {
    let relay = LocalRelay::start().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    let unset = add(&space, 5_000);
    let other = add(&space, 6_000);
    now(space.create("tasks", [("original", Value::from(other.clone()))])).unwrap();
    synced(&a).await;
    eventually("the set file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert!(committed(&relay, space.id(), &other).await);
    assert!(!committed(&relay, space.id(), &unset).await);
}
