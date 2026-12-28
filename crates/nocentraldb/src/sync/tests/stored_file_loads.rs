//! A member loads a stored file it received (RFC 0022, "Loading on
//! demand", "What a member sees before the bytes arrive"; RFC 0009,
//! "Files"; NOC-853): `keep` loads it and resolves once it is local,
//! `release` deletes the local copy and refuses one whose upload is open,
//! `save` writes its bytes without keeping them, `open` and `subscribe`
//! give its state, and `db.files().subscribe()` reports each load. The
//! relay server runs these, also under the Lambda harness, which serves
//! no downloads of stored files.

use std::io::Read;
use std::time::Duration;

use futures_util::StreamExt;

use super::super::http_faults::{self, Get};
use super::stored_files::{A, B, add, bytes, lock, parts_relay, received, share};
use super::support::*;
use crate::keys::{Keys, Secrets};
use crate::value::Value;
use crate::{Db, ErrorCode, File, FileState};

/// A writes a task with a file of `len` bytes into a space it shares with
/// B; once B received the task, both databases, A's space, B's copy of
/// the file and A's own.
async fn received_file(relay: &LocalRelay, len: usize) -> (Db, Db, crate::Space, File, File) {
    let b = open_with(B, &relay.url(), &lock()).await;
    received_file_by(relay, len, b).await
}

/// B's database in `dir`, its store of stored files on disk.
async fn open_on_disk(relay: &LocalRelay, dir: &TempDir) -> Db {
    let key_file = dir.0.join("member.key");
    if !key_file.exists() {
        let keys = Keys::of_account(Secrets::new([B; 32], [B ^ 0x80; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = crate::OpenOptions::new(&lock())
        .path(dir.0.join("data"))
        .key_file(key_file)
        .relay(&relay.url());
    Db::open(options).await.expect("the test lock opens")
}

/// [`received_file`] with B's database `b`.
async fn received_file_by(
    relay: &LocalRelay,
    len: usize,
    b: Db,
) -> (Db, Db, crate::Space, File, File) {
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let mine = add(&space, len);
    let task = now(space.create("tasks", [("original", Value::from(mine.clone()))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    eventually("A's file is committed", || {
        space.status().current().files_waiting == 0
    })
    .await;
    let theirs = now(now(b.spaces().get(space.id())).unwrap().get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
    (a, b, space, theirs, mine)
}

fn read_all(space: &crate::Space, file: &File) -> Vec<u8> {
    let mut read = Vec::new();
    now(space.files().reader(file))
        .unwrap()
        .read_to_end(&mut read)
        .unwrap();
    read
}

async fn within<F: std::future::Future>(what: &str, future: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(20), future)
        .await
        .unwrap_or_else(|_| panic!("{what}: not in time"))
}

/// What B's database `b` saw of the load of `file` of `space`, for a wait
/// that ran out (NOC-1020): how many times its session was welcomed, so
/// whether a new connection started the waits over; how many times it
/// asked the relay for the file; when it tries again; and how far a
/// download got.
fn load_seen(b: &Db, space: crate::SpaceId, file: &File) -> String {
    let key = (space.0, file.file_id());
    let inner = crate::db::lock(&b.inner);
    let welcomes = inner.sync.as_ref().map_or(0, |sync| sync.welcomes);
    let fetched = inner.loads.fetched.get(&key).copied().unwrap_or(0);
    let next = inner
        .loads
        .next_try(key)
        .map(|at| at.saturating_duration_since(std::time::Instant::now()));
    let fetching = inner.loads.fetching.get(&key);
    format!("welcomes {welcomes}, fetched {fetched}, next try in {next:?}, fetching {fetching:?}")
}

/// [`within`], saying what B saw of the load of `file` when it runs out.
async fn within_load<F: std::future::Future>(
    what: &str,
    b: &Db,
    space: crate::SpaceId,
    file: &File,
    future: F,
) -> F::Output {
    match tokio::time::timeout(Duration::from_secs(20), future).await {
        Ok(output) => output,
        Err(_) => panic!("{what}: not in time; {}", load_seen(b, space, file)),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_keeps_a_file_it_received_and_reads_it() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 9 * 1024 * 1024).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
    assert!(!now(theirs.files().info(&file)).unwrap().local);

    within("keep", theirs.files().keep(&file)).await.unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Here);
    assert_eq!(read_all(&theirs, &file), bytes(9 * 1024 * 1024));
    assert!(now(b.files().local_size()).unwrap() > 9 * 1024 * 1024);
}

#[tokio::test(flavor = "multi_thread")]
async fn release_deletes_a_kept_copy_and_keep_loads_it_again() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    within("keep", theirs.files().keep(&file)).await.unwrap();

    now(theirs.files().release(&file)).unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Remote);
    assert_eq!(now(b.files().local_size()).unwrap(), 0);
    // The reference stays: keep loads the file again.
    within("keep again", theirs.files().keep(&file))
        .await
        .unwrap();
    assert_eq!(read_all(&theirs, &file), bytes(100_000));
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
    assert_eq!(refused.code(), ErrorCode::NotAllowed, "{refused}");
    assert_eq!(now(space.files().open(&file)).unwrap(), FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn save_writes_a_file_without_keeping_it() {
    let relay = parts_relay().await;
    let (_a, b, space, file, mine) = received_file(&relay, 200_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let mut saved = Vec::new();
    within("save", theirs.files().save(&file, &mut saved))
        .await
        .unwrap();
    assert_eq!(saved, bytes(200_000));
    assert!(!now(theirs.files().info(&file)).unwrap().local);
    assert_eq!(now(b.files().local_size()).unwrap(), 0);

    // A local file saves from the store.
    let mut ours = Vec::new();
    within("save a local file", space.files().save(&mine, &mut ours))
        .await
        .unwrap();
    assert_eq!(ours, bytes(200_000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_relay_does_not_hold_reads_waiting_and_keep_waits() {
    let relay = LocalRelay::with_file_bytes(1_000).await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let file = add(&space, 5_000);
    let task = now(space.create("tasks", [("original", Value::from(file))]))
        .unwrap()
        .ids[0];
    eventually("B receives the task", || received(&b, space.id(), task)).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let file = now(theirs.get("tasks", task))
        .unwrap()
        .unwrap()
        .get::<File>("original")
        .unwrap()
        .unwrap();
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
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let mut states = theirs.files().subscribe(&file);
    let mut loads = b.files().subscribe();
    assert_eq!(
        within("the first state", states.next()).await,
        Some(FileState::Remote)
    );

    within("keep", theirs.files().keep(&file)).await.unwrap();
    let mut last = None;
    while last != Some(FileState::Here) {
        last = within("the state follows the load", states.next()).await;
    }
    let event = within("the load is reported", loads.next()).await.unwrap();
    assert_eq!(event.space, space.id());
    assert_eq!(event.file, file);
    assert_eq!(event.state, FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_whose_bytes_do_not_open_reads_damaged_naming_the_writer() {
    let relay = parts_relay().await;
    let (a, b, space, file, _) = received_file(&relay, 100_000).await;
    rusqlite::Connection::open(relay.dir.database())
        .unwrap()
        .execute_batch("UPDATE file_parts SET bytes = zeroblob(length(bytes))")
        .unwrap();
    let theirs = now(b.spaces().get(space.id())).unwrap();

    let refused = within("keep", theirs.files().keep(&file))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileDamaged, "{refused}");
    assert_eq!(
        now(theirs.files().open(&file)).unwrap(),
        FileState::Damaged { author: a.member() }
    );
}

/// Sets what downloads from `relay` do, at whichever of its ports a URL
/// names.
fn downloads(relay: &LocalRelay, get: Get) {
    http_faults::set_get(relay.addr.port(), get);
    http_faults::set_get(relay.proxy.addr.port(), get);
}

/// Where each download from `relay` started.
fn gets(relay: &LocalRelay) -> Vec<u64> {
    let mut gets = http_faults::gets(relay.addr.port());
    gets.extend(http_faults::gets(relay.proxy.addr.port()));
    gets
}

fn keep_in_background(
    space: &crate::Space,
    file: &File,
) -> tokio::task::JoinHandle<Result<(), crate::Error>> {
    let space = space.clone();
    let file = file.clone();
    tokio::spawn(async move { space.files().keep(&file).await })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_answered_404_waits_and_tries_again_later_without_reconnecting() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    downloads(&relay, Get::Status(404));
    let connections = welcomes(&b);
    let keep = keep_in_background(&theirs, &file);
    eventually("the file reads waiting", || {
        now(theirs.files().open(&file)).unwrap() == FileState::Waiting
    })
    .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let tries = gets(&relay).len();
    assert!(
        (2..=7).contains(&tries),
        "{tries} tries in 3 s: the wait doubles"
    );
    assert_eq!(welcomes(&b), connections, "the session never reconnected");
    assert!(!keep.is_finished());

    downloads(&relay, Get::Pass);
    within("keep", keep).await.unwrap().unwrap();
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Here);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_of_another_length_waits_without_reconnecting() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    downloads(&relay, Get::Short);
    let mut loads = b.files().subscribe();
    let keep = keep_in_background(&theirs, &file);
    let event = within("the failed load is reported", loads.next())
        .await
        .unwrap();
    assert_eq!(event.state, FileState::Waiting);
    assert_eq!(
        b.sync().current().connection,
        crate::sync::Connection::Connected
    );
    keep.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_breaks_resumes_from_the_chunks_that_verified() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 9 * 1024 * 1024).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    downloads(&relay, Get::BreakOnce(1_000_000));
    let mut states = theirs.files().subscribe(&file);
    within_load("keep", &b, space.id(), &file, theirs.files().keep(&file))
        .await
        .unwrap();
    assert_eq!(read_all(&theirs, &file), bytes(9 * 1024 * 1024));
    let starts = gets(&relay);
    assert!(
        starts.len() >= 2 && starts[0] == 0 && starts[1] > 0,
        "the second download asks for a range: {starts:?}"
    );
    // The bytes so far count the file's bytes, whole chunks of them after
    // a break.
    while let Ok(Some(state)) =
        tokio::time::timeout(Duration::from_millis(100), states.next()).await
    {
        if let FileState::Fetching { received, size } = state {
            assert_eq!(size, file.size());
            assert!(received <= size);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_chunk_in_the_middle_keeps_the_chunks_before_it() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 300_000).await;
    rusqlite::Connection::open(relay.dir.database())
        .unwrap()
        .execute_batch(
            "UPDATE file_parts SET bytes = CAST(substr(bytes, 1, 150000) || zeroblob(64) || substr(bytes, 150065) AS BLOB)",
        )
        .unwrap();
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let refused = within("keep", theirs.files().keep(&file))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::FileDamaged, "{refused}");
    let local = {
        let inner = crate::db::lock(&b.inner);
        inner
            .files
            .as_ref()
            .unwrap()
            .local(space.id().0, file.file_id())
            .unwrap()
    };
    assert!(
        matches!(local, ncdb_core::file_store::Local::Partial(n) if n > 0),
        "{local:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn save_of_a_file_that_is_not_local_is_unavailable_without_a_connection() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 3_000).await;
    now(b.sync().pause());
    let theirs = now(b.spaces().get(space.id())).unwrap();
    let refused = within("save", theirs.files().save(&file, Vec::new()))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Unavailable, "{refused}");
}

/// How many times B's session was welcomed by the relay.
fn welcomes(b: &Db) -> u64 {
    crate::db::lock(&b.inner).sync.as_ref().unwrap().welcomes
}

/// Waits until B's next try of `file` of `space` lies more than `ahead`
/// away: B just asked for it, after a wait that grew past `ahead`.
async fn after_a_long_wait(b: &Db, space: crate::SpaceId, file: &File, ahead: Duration) {
    let key = (space.0, file.file_id());
    let grown = || {
        crate::db::lock(&b.inner)
            .loads
            .next_try(key)
            .is_some_and(|at| at.saturating_duration_since(std::time::Instant::now()) > ahead)
    };
    let start = std::time::Instant::now();
    while !grown() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the wait grows: not in time; {}",
            load_seen(b, space, file)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_waits_is_asked_for_again_on_a_new_connection() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    downloads(&relay, Get::Status(404));
    let keep = keep_in_background(&theirs, &file);
    after_a_long_wait(&b, space.id(), &file, Duration::from_secs(8)).await;
    downloads(&relay, Get::Pass);
    relay.proxy.cut();
    relay.proxy.restore();
    tokio::time::timeout(Duration::from_secs(6), keep)
        .await
        .expect("keep resolves well before the next try")
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_waits_is_asked_for_again_once_new_changes_arrive() {
    let relay = parts_relay().await;
    let (_a, b, space, file, _) = received_file(&relay, 100_000).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    // The relay does not hold the file for a while.
    let relay_db = rusqlite::Connection::open(relay.dir.database()).unwrap();
    relay_db
        .execute_batch("CREATE TABLE held AS SELECT * FROM files; DELETE FROM files")
        .unwrap();
    let keep = keep_in_background(&theirs, &file);
    after_a_long_wait(&b, space.id(), &file, Duration::from_secs(5)).await;
    assert_eq!(now(theirs.files().open(&file)).unwrap(), FileState::Waiting);

    relay_db
        .execute_batch("INSERT INTO files SELECT * FROM held")
        .unwrap();
    now(space.create("tasks", [("title", Value::from("a new change"))])).unwrap();
    tokio::time::timeout(Duration::from_secs(3), keep)
        .await
        .expect("keep resolves well before the next try")
        .unwrap()
        .unwrap();
}

/// The `.part.lock` files in the store of B's database `b`.
fn part_locks(b: &Db) -> Vec<std::path::PathBuf> {
    let database = crate::db::lock(&b.inner).loads.added.database().unwrap();
    let files = ncdb_core::file_store::layout::directory(&database);
    let mut locks = Vec::new();
    for space in std::fs::read_dir(files).into_iter().flatten() {
        for entry in std::fs::read_dir(space.unwrap().path()).unwrap() {
            let path = entry.unwrap().path();
            if path.to_string_lossy().ends_with(".part.lock") {
                locks.push(path);
            }
        }
    }
    locks
}

/// Leaves a `.part.lock` for `file` of `space` in B's store, as a
/// download that ended without its clean-up does.
fn leave_a_part_lock(b: &Db, space: crate::SpaceId, file: &File) {
    let database = crate::db::lock(&b.inner).loads.added.database().unwrap();
    let lock = crate::stored_file::PartLock::take(&database, space.0, file.file_id()).unwrap();
    drop(lock.unwrap());
    assert_eq!(part_locks(b).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_s_lock_file_goes_with_the_download_release_and_the_store_s_clean_up() {
    let relay = parts_relay().await;
    let dir = TempDir::new();
    let b = open_on_disk(&relay, &dir).await;
    let (_a, b, space, file, _) = received_file_by(&relay, 100_000, b).await;
    let theirs = now(b.spaces().get(space.id())).unwrap();
    within("keep", theirs.files().keep(&file)).await.unwrap();
    assert_eq!(part_locks(&b), Vec::<std::path::PathBuf>::new());

    leave_a_part_lock(&b, space.id(), &file);
    now(theirs.files().release(&file)).unwrap();
    assert_eq!(part_locks(&b), Vec::<std::path::PathBuf>::new());

    leave_a_part_lock(&b, space.id(), &file);
    drop(theirs);
    drop(b);
    let b = open_on_disk(&relay, &dir).await;
    assert_eq!(part_locks(&b), Vec::<std::path::PathBuf>::new());
}
