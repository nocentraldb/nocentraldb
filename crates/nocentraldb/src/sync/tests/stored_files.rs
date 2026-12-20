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
use crate::{Db, File, FileMeta, FileState, ObjectId};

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
        .decode_mut(file.id.as_bytes(), &mut id)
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

/// A writes a task with a file of `len` bytes into a space it shares with
/// B; once B received the task, B's copy of the file.
async fn received_file(relay: &LocalRelay, len: usize) -> (Db, Db, crate::Space, File, Vec<u8>) {
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = add(&space, len);
    let task = now(space.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    let theirs = now(now(b.spaces().get(space.id())).unwrap().get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    (a, b, space, theirs, bytes(len))
}

fn read_all(space: &crate::Space, file: &File) -> Vec<u8> {
    use std::io::Read;
    let mut read = Vec::new();
    now(space.files().reader(file))
        .unwrap()
        .read_to_end(&mut read)
        .unwrap();
    read
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_keeps_a_file_it_received_and_reads_it() {
    let relay = LocalRelay::start().await;
    let (_a, b, space, file, content) = received_file(&relay, 9 * 1024 * 1024).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
    assert!(!now(theirs.files().info(&file)).unwrap().local);

    theirs.files().keep(&file).await.unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(read_all(&theirs, &file), content);
    assert!(now(b.files().local_size()).unwrap() > content.len() as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_deletes_a_kept_copy_and_keep_loads_it_again() {
    let relay = LocalRelay::start().await;
    let (_a, b, space, file, content) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    theirs.files().keep(&file).await.unwrap();

    now(theirs.files().release(&file)).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
    assert_eq!(now(b.files().local_size()).unwrap(), 0);
    // The reference stays: keep loads the file again.
    theirs.files().keep(&file).await.unwrap();
    assert_eq!(read_all(&theirs, &file), content);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_refuses_a_file_whose_upload_is_open() {
    let db = Db::open(crate::OpenOptions::new(&lock()).in_memory())
        .await
        .unwrap();
    let space = now(db.spaces().create()).unwrap();
    let file = add(&space, 3_000);
    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();
    let refused = now(space.files().release(&file)).unwrap_err();
    assert_eq!(refused.code(), crate::ErrorCode::NotAllowed);
    assert_eq!(now(space.files().open(&file)).unwrap(), FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn save_writes_a_file_without_keeping_it() {
    let relay = LocalRelay::start().await;
    let (_a, b, space, file, content) = received_file(&relay, 200_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let mut saved = Vec::new();
    theirs.files().save(&file, &mut saved).await.unwrap();
    assert_eq!(saved, content);
    assert!(!now(theirs.files().info(&file)).unwrap().local);
    assert_eq!(now(b.files().local_size()).unwrap(), 0);

    // A local file saves from the store.
    let mut ours = Vec::new();
    space.files().save(&file, &mut ours).await.unwrap();
    assert_eq!(ours, content);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_relay_does_not_hold_reads_waiting_until_it_arrives() {
    let relay = LocalRelay::with_file_bytes(1_000).await;
    let (_a, b, space, file, _) = received_file(&relay, 5_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let keep = {
        let theirs = theirs.clone();
        let file = file.clone();
        tokio::spawn(async move { theirs.files().keep(&file).await })
    };
    eventually("B reads the file as waiting", || {
        now(theirs.files().open(&file)).unwrap() == FileState::Waiting
    })
    .await;
    assert!(!keep.is_finished(), "keep resolves once the file is local");
    keep.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_follows_a_file_s_state_and_every_load() {
    use futures_util::StreamExt;
    let relay = LocalRelay::start().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let mut states = theirs.files().subscribe(&file);
    let mut loads = b.files().subscribe();
    assert_eq!(states.next().await, Some(FileState::Remote));

    theirs.files().keep(&file).await.unwrap();
    let mut last = None;
    while last != Some(FileState::Here) {
        last = tokio::time::timeout(std::time::Duration::from_secs(10), states.next())
            .await
            .expect("the state follows the load")
            ;
    }
    let event = tokio::time::timeout(std::time::Duration::from_secs(10), loads.next())
        .await
        .expect("the load is reported")
        .unwrap();
    assert_eq!(event.space, space.id());
    assert_eq!(event.file, file);
    assert_eq!(event.state, FileState::Here);
}
