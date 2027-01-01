//! RFC 0015, "In the SDK": the app passes `OpenOptions::admission`, a
//! function that fetches an admission from its backend for the account's
//! identity. When the relay refuses a genesis with `not_allowed`, the SDK
//! calls it, presents the answer with `admit`, and pushes the genesis
//! again, once. A function that fails, a text that is no admission, or an
//! admission the relay does not take leaves the genesis refused, and its
//! refusal names which (pm, 2026-11-23, NOC-469; names by Carsten,
//! 2026-11-23, NOC-493; NOC-984).

use std::collections::BTreeSet;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::SigningKey;
use ncdb_core::admission::Admission;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{Config, Relay};
use ncdb_relay_server::Server;

use super::support::*;
use crate::db::{Db, OpenOptions};

const ME: Who = 1;
/// The relay id of the test servers (`support`).
const RELAY_ID: [u8; 16] = [0x5e; 16];

fn admission_key() -> SigningKey {
    SigningKey::from_bytes(&[0x5a; 32])
}

/// A relay server that lists no account and takes the admissions of the
/// admission key; its address.
pub(super) async fn admitting(dir: &TempDir) -> SocketAddr {
    let store = SqliteStore::open(&dir.database()).expect("the relay's database opens");
    let mut config = Config::new(BTreeSet::new());
    config.admission_keys = BTreeSet::from([admission_key().verifying_key().to_bytes()]);
    let server = Server::bind("127.0.0.1:0", Relay::new(store, config), RELAY_ID)
        .await
        .expect("the server binds");
    let addr = server.local_addr().expect("an address");
    tokio::spawn(server.run());
    addr
}

/// The app's backend: an admission of `identity` for 10 spaces, for an
/// hour, of version 2 with a file limit when it gives one.
fn sign(identity: &str) -> String {
    sign_with(identity, None)
}

fn sign_with(identity: &str, file_bytes: Option<u64>) -> String {
    let bytes: Vec<u8> = (0..identity.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&identity[i..i + 2], 16).unwrap())
        .collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let identity: [u8; 32] = bytes.try_into().expect("32 bytes");
    let key = admission_key();
    let admission = match file_bytes {
        None => Admission::sign(&key, RELAY_ID.to_vec(), identity, now + 3600, 10),
        Some(limit) => Admission::sign_with_file_bytes(
            &key,
            RELAY_ID.to_vec(),
            identity,
            now + 3600,
            10,
            limit,
        ),
    };
    admission.to_string()
}

async fn open(url: &str, options: impl FnOnce(OpenOptions) -> OpenOptions) -> Db {
    let options = options(OpenOptions::new(LOCK).in_memory().relay(url));
    Db::open_as(options, [ME; 32], [ME ^ 0x80; 32], account())
        .await
        .expect("the test lock opens")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_genesis_is_admitted_through_the_apps_function_and_pushed_again() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    let calls = Arc::new(AtomicUsize::new(0));
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (counted, seen) = (calls.clone(), asked.clone());
    let db = open(&url, move |options| {
        options.admission(move |identity: String| {
            counted.fetch_add(1, Ordering::SeqCst);
            seen.lock().unwrap().push(identity.clone());
            async move { Ok::<_, Infallible>(sign(&identity)) }
        })
    })
    .await;
    db.spaces().create().await.unwrap();
    let status = synced(&db).await;
    assert_eq!(status.refused, 0);
    // One admission covers the account space and the app's space.
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(*asked.lock().unwrap(), [db.account().identity().unwrap()]);
}

/// The SDK reads an admission of version 2, `ncdb-admit-2:`, as it reads
/// one of version 1 (RFC 0015, "The admission").
#[tokio::test(flavor = "multi_thread")]
async fn an_admission_with_a_file_limit_admits_the_genesis_too() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    let db = open(&url, move |options| {
        options.admission(move |identity: String| async move {
            let text = sign_with(&identity, Some(1 << 30));
            assert!(text.starts_with("ncdb-admit-2:"), "{text}");
            Ok::<_, Infallible>(text)
        })
    })
    .await;
    db.spaces().create().await.unwrap();
    assert_eq!(synced(&db).await.refused, 0);
}

/// An admission signed by a key the relay does not take.
fn foreign(identity: &str) -> String {
    let theirs = SigningKey::from_bytes(&[0x7b; 32]);
    let ours = admission_key().verifying_key().to_bytes();
    let signed = sign(identity);
    assert_ne!(theirs.verifying_key().to_bytes(), ours);
    let admission: Admission = signed.parse().unwrap();
    Admission::sign(
        &theirs,
        admission.relay_id,
        admission.identity,
        admission.until,
        admission.spaces,
    )
    .to_string()
}

/// The code of the genesis of `space` in its status, once the relay
/// refused it.
async fn genesis_code(space: &crate::Space) -> String {
    eventually("the relay refused the genesis", || {
        !space.status().current().refused.is_empty()
    })
    .await;
    let status = space.status().current();
    let genesis = status.refused.first().expect("a refused change");
    genesis.code.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_admission_failure_shows_its_reason_on_the_refused_genesis() {
    type Answer = fn(&str) -> Result<String, &'static str>;
    let cases: [(Answer, &str); 4] = [
        (|_| Err("the backend is down"), "admission_failed"),
        (|_| Ok("ncdb-admit-1:AAAA".to_owned()), "admission_invalid"),
        (|_| Ok("not one".to_owned()), "admission_invalid"),
        (|identity| Ok(foreign(identity)), "admission_refused"),
    ];
    for (answer, code) in cases {
        let dir = TempDir::new();
        let url = format!("ws://{}", admitting(&dir).await);
        let db = open(&url, move |options| {
            options.admission(move |identity: String| async move { answer(&identity) })
        })
        .await;
        let space = db.spaces().create().await.unwrap();
        assert_eq!(genesis_code(&space).await, code);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_option_the_refused_genesis_keeps_not_allowed() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    let db = open(&url, |options| options).await;
    let space = db.spaces().create().await.unwrap();
    assert_eq!(genesis_code(&space).await, "not_allowed");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_option_a_refused_genesis_stays_refused() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    let db = open(&url, |options| options).await;
    db.spaces().create().await.unwrap();
    eventually("the relay refused the geneses", || {
        let status = db.sync().current();
        status.unconfirmed == 0 && status.refused > 0
    })
    .await;
}

/// A title of 300 KiB: its change goes up through an upload.
fn large_title() -> String {
    "x".repeat(300 * 1024)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_whose_first_push_holds_an_uploaded_change_is_admitted_in_one_sync() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    let db = open(&url, |options| {
        options.admission(|identity: String| async move { Ok::<_, Infallible>(sign(&identity)) })
    })
    .await;
    let space = db.spaces().create().await.unwrap();
    let big = large_title();
    for i in 0..40 {
        let title = if i % 7 == 3 {
            big.clone()
        } else {
            format!("t{i}")
        };
        space
            .write(|tx| {
                tx.create(
                    "tasks",
                    [("title", crate::value::Value::from(title.as_str()))],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }
    let status = synced(&db).await;
    assert_eq!(
        status.refused, 0,
        "the relay refused a change of the new space"
    );
}

/// The app's backend: an admission for the account space alone on its
/// first call, `then` on its second, for the app's space, and an admission
/// for 10 spaces from its third on; and its count of calls.
fn backend(
    then: fn(&str) -> Result<String, &'static str>,
) -> (
    impl Fn(String) -> std::future::Ready<Result<String, &'static str>> + Send + Sync + 'static,
    Arc<AtomicUsize>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let fetch = move |identity: String| {
        let answer = match counted.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(sign_for(&identity, 1)),
            1 => then(&identity),
            _ => Ok(sign_for(&identity, 10)),
        };
        std::future::ready(answer)
    };
    (fetch, calls)
}

/// Writes a task into `space`, so the space holds a change besides its
/// genesis.
async fn write_task(space: &crate::Space) {
    space
        .write(|tx| {
            tx.create("tasks", [("title", crate::value::Value::from("first"))])?;
            Ok(())
        })
        .await
        .unwrap();
}

/// Syncs `db` until the relay refused the genesis of a new space with
/// `code`, connects again and checks that the space, with a change written
/// before its first push, reaches the relay.
async fn refused_then_admitted(db: &Db, calls: &AtomicUsize, code: &str) {
    synced(db).await;
    db.sync().pause().await;
    let space = db.spaces().create().await.unwrap();
    write_task(&space).await;
    db.sync().resume().await;
    assert_eq!(genesis_code(&space).await, code);
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    db.sync().pause().await;
    db.sync().resume().await;
    let status = synced(db).await;
    assert_eq!(status.refused, 0, "a change of the space stayed refused");
    assert!(space.status().current().refused.is_empty());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_genesis_whose_admission_failed_goes_up_again_on_the_next_connection() {
    type Answer = fn(&str) -> Result<String, &'static str>;
    let cases: [(Answer, &str); 4] = [
        (|_| Err("the backend is down"), "admission_failed"),
        (|_| Ok("not one".to_owned()), "admission_invalid"),
        (|identity| Ok(foreign(identity)), "admission_refused"),
        // An admission the relay takes, whose one space is spent.
        (|identity| Ok(sign_for(identity, 1)), "not_allowed"),
    ];
    for (then, code) in cases {
        let dir = TempDir::new();
        let url = format!("ws://{}", admitting(&dir).await);
        let (fetch, calls) = backend(then);
        let db = open(&url, move |options| options.admission(fetch)).await;
        refused_then_admitted(&db, &calls, code).await;
    }
}

/// An admission of `identity` for `spaces` spaces, for an hour, with a
/// file limit of 1 GiB, so its spaces hold stored files.
pub(super) fn sign_files(identity: &str, spaces: u64) -> String {
    let admission: Admission = sign(identity).parse().unwrap();
    Admission::sign_with_file_bytes(
        &admission_key(),
        admission.relay_id,
        admission.identity,
        admission.until,
        spaces,
        1 << 30,
    )
    .to_string()
}

/// An admission of `identity` for `spaces` spaces, for an hour.
fn sign_for(identity: &str, spaces: u64) -> String {
    let admission: Admission = sign(identity).parse().unwrap();
    Admission::sign(
        &admission_key(),
        admission.relay_id,
        admission.identity,
        admission.until,
        spaces,
    )
    .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_option_a_refused_genesis_stays_refused_on_the_next_connection() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    let db = open(&url, |options| options).await;
    let space = db.spaces().create().await.unwrap();
    assert_eq!(genesis_code(&space).await, "not_allowed");
    db.sync().pause().await;
    db.sync().resume().await;
    eventually("connected again", || {
        db.sync().current().connection == crate::sync::Connection::Connected
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(genesis_code(&space).await, "not_allowed");
}

/// The refusals of `space` in its status, by code.
fn refusal_codes(space: &crate::Space) -> Vec<String> {
    let status = space.status().current();
    status.refused.iter().map(|r| r.code.clone()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_that_keeps_refusing_gets_only_the_genesis_and_one_call_per_connection() {
    let dir = TempDir::new();
    let url = format!("ws://{}", admitting(&dir).await);
    // The backend admits the account space, then stays down.
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let fetch = move |identity: String| {
        std::future::ready(match counted.fetch_add(1, Ordering::SeqCst) {
            0 => Ok(sign_for(&identity, 1)),
            _ => Err("the backend is down"),
        })
    };
    let db = open(&url, move |options| options.admission(fetch)).await;
    synced(&db).await;
    db.sync().pause().await;
    let space = db.spaces().create().await.unwrap();
    write_task(&space).await;
    db.sync().resume().await;
    assert_eq!(genesis_code(&space).await, "admission_failed");
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    // A sustained connection: a later write calls the function no more,
    // and nothing after the genesis goes up to be refused.
    write_task(&space).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(refusal_codes(&space), ["admission_failed"]);

    for connection in 3..5 {
        db.sync().pause().await;
        db.sync().resume().await;
        eventually("the function was called again", || {
            calls.load(Ordering::SeqCst) == connection
        })
        .await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(calls.load(Ordering::SeqCst), connection);
        assert_eq!(refusal_codes(&space), ["admission_failed"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_admit_the_relay_cannot_take_now_keeps_not_allowed() {
    let relay = super::fake::FakeRelay::start(super::fake::Trouble::AdmitUnavailable).await;
    let db = open(&relay.url(), |options| {
        options.admission(|identity: String| async move { Ok::<_, Infallible>(sign(&identity)) })
    })
    .await;
    let space = db.spaces().create().await.unwrap();
    assert_eq!(genesis_code(&space).await, "not_allowed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_refused_for_another_reason_stays_refused_across_a_reconnect() {
    let relay =
        super::fake::FakeRelay::start(super::fake::Trouble::RejectPush("author_not_member")).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let db = open(&relay.url(), move |options| {
        options.admission(move |identity: String| {
            counted.fetch_add(1, Ordering::SeqCst);
            async move { Ok::<_, Infallible>(sign(&identity)) }
        })
    })
    .await;
    let space = db.spaces().create().await.unwrap();
    assert_eq!(genesis_code(&space).await, "author_not_member");
    let connections = relay.connections();
    db.sync().pause().await;
    db.sync().resume().await;
    eventually("connected again", || relay.connections() > connections).await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(
        refusal_codes(&space)
            .iter()
            .all(|c| c == "author_not_member")
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
