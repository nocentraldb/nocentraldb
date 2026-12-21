//! A stored file goes up before the change that names it (RFC 0022, "On a
//! member", "Writing", "Pushing when a file waits"; RFC 0009, "Files";
//! NOC-853): the SDK uploads it in parts, commits it, and only then pushes
//! the change, so a member that receives the change can load the file at
//! once. A file the relay refuses waits, the change goes up anyway, and
//! the space's status says so; a file no write sets never goes up.

use std::io::Cursor;

use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::file::FileStore as _;

use super::super::http_faults::{self, Mode};
use super::support::*;
use crate::members::{AddMember, Role};
use crate::value::Value;
use crate::{Db, File, FileMeta, ObjectId};

pub(super) const A: Who = 1;
pub(super) const B: Who = 2;

/// The test model with `tasks.original`, a stored file.
pub(super) fn lock() -> String {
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
pub(super) fn bytes(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

pub(super) fn add(space: &crate::Space, len: usize) -> File {
    now(space.files().add(
        Cursor::new(bytes(len)),
        FileMeta::new(len as u64).media_type("image/jpeg"),
    ))
    .unwrap()
}

/// Whether the relay's store holds `file` of `space` committed.
pub(super) async fn committed(relay: &LocalRelay, space: crate::SpaceId, file: &File) -> bool {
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

pub(super) fn received(b: &Db, space: crate::SpaceId, task: ObjectId) -> bool {
    let Ok(space) = now(b.spaces().get(space)) else {
        return false;
    };
    now(space.get("tasks", task)).unwrap().is_some()
}

pub(super) async fn share(a: &Db, b: &Db, space: &crate::Space) {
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

/// The relay server, also when NCDB_TEST_RELAY=lambda: the Lambda
/// harness serves parts on a port of its own, which a test's hold on the
/// parts cannot name.
pub(super) async fn parts_relay() -> LocalRelay {
    let relay = LocalRelay::server(None).await;
    // A port an earlier test's relay had may come back: what that test set
    // for its puts and downloads does not hold for this relay.
    http_faults::forget(relay.addr.port());
    http_faults::forget(relay.proxy.addr.port());
    relay
}

/// Sets what the parts A puts to `relay` do, at whichever of its ports a
/// part's URL names.
fn parts(relay: &LocalRelay, mode: Mode) {
    http_faults::set(relay.addr.port(), mode);
    http_faults::set(relay.proxy.addr.port(), mode);
}

/// Every part A put to `relay`, by URL, and whether it went through.
fn puts(relay: &LocalRelay) -> Vec<(String, bool)> {
    let mut puts = http_faults::puts(relay.addr.port());
    puts.extend(http_faults::puts(relay.proxy.addr.port()));
    puts
}

fn held(relay: &LocalRelay) -> usize {
    http_faults::held(relay.addr.port()) + http_faults::held(relay.proxy.addr.port())
}

/// Waits long enough for a push that would go up to arrive.
async fn a_while() {
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_made_during_an_upload_waits_for_its_own_file() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    parts(&relay, Mode::Hold);
    let first = add(&space, 17 * 1024 * 1024);
    let one = now(space.create("tasks", [("original", Value::from(first.clone()))]))
        .unwrap()
        .ids[0];
    eventually("A puts the first file's parts", || held(&relay) > 0).await;
    // Written while the first file goes up: its file does not go up at
    // all, so its change must wait for it.
    let second = add(&space, 5_000);
    let two = now(space.create("tasks", [("original", Value::from(second.clone()))]))
        .unwrap()
        .ids[0];
    parts(&relay, Mode::Fail);

    eventually("B receives the first task", || {
        received(&b, space.id(), one)
    })
    .await;
    assert!(committed(&relay, space.id(), &first).await);
    a_while().await;
    assert!(
        !received(&b, space.id(), two),
        "a change goes up only after its file"
    );
    assert!(!committed(&relay, space.id(), &second).await);

    parts(&relay, Mode::Pass);
    eventually("B receives the second task", || {
        received(&b, space.id(), two)
    })
    .await;
    assert!(committed(&relay, space.id(), &second).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_that_fails_on_the_way_holds_the_push_until_it_goes_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    parts(&relay, Mode::Fail);
    let file = add(&space, 5_000);
    let task = now(space.create("tasks", [("original", Value::from(file.clone()))]))
        .unwrap()
        .ids[0];

    a_while().await;
    assert!(
        !received(&b, space.id(), task),
        "a failure on the way is no refusal: the change waits"
    );
    let status = space.status().current();
    assert_eq!((status.files_waiting, status.file_quota), (1, false));

    parts(&relay, Mode::Pass);
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    assert!(committed(&relay, space.id(), &file).await);
    eventually("nothing waits on A", || {
        space.status().current().files_waiting == 0
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_part_goes_up_again_under_a_fresh_url_and_only_it() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::FailNext(1));
    // Three parts.
    let file = add(&space, 17 * 1024 * 1024);
    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();

    eventually("the file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert!(committed(&relay, space.id(), &file).await);
    let puts = puts(&relay);
    let failed: Vec<_> = puts.iter().filter(|(_, went)| !went).collect();
    let went: Vec<_> = puts.iter().filter(|(_, went)| *went).collect();
    assert_eq!((failed.len(), went.len()), (1, 3), "{puts:?}");
    assert!(
        went.iter().all(|(url, _)| *url != failed[0].0),
        "the part goes up again under a URL of its own"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_more_than_twenty_parts_goes_up_whole() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Pass);
    // 21 parts: 20 of 8 MiB and a last one.
    let file = add(&space, 20 * 8 * 1024 * 1024 + 1_000);
    now(space.create("tasks", [("original", Value::from(file.clone()))])).unwrap();

    eventually("the file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert!(committed(&relay, space.id(), &file).await);
    let went = puts(&relay).iter().filter(|(_, went)| *went).count();
    assert_eq!(went, 21);
}
