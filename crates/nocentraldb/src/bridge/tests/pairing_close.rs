//! A session that closes its database ends the pairing calls it started
//! (NOC-1060): a call that waits for a pairing request to complete holds
//! the database, so before this the database stayed open, and kept
//! syncing, until the request lapsed, 10 minutes later, and the next open
//! of the same name synced in a second loop beside it.

use std::time::{Duration, Instant};

use ncdb_core::cbor::Value;

use super::pairing_mailbox::{listed, posted, runtime};
use super::shared::{Dir, page};
use super::{field, map, ok, text};
use crate::bridge::{Bridge, Databases};
use crate::db::lock;
use crate::sync::tests::support::{self, LocalRelay};
use crate::sync::trace::written;

/// The number of the sync loop of the database `session` has open.
fn loop_of(session: &Bridge) -> u64 {
    let db = session.db.as_ref().expect("an open database");
    lock(&db.inner)
        .sync
        .as_ref()
        .expect("a database that syncs")
        .loop_id
}

/// Whether the loop `n` wrote that it stopped.
fn stopped(n: u64) -> bool {
    let prefix = format!("loop {n} stopped");
    written().iter().any(|line| line.starts_with(&prefix))
}

/// A session of `databases` that opens "phone" with `relay`, waiting to
/// be paired when `pairing`.
fn phone(databases: &Databases, relay: &LocalRelay, pairing: bool) -> Bridge {
    let mut session = databases.session();
    let mut args = page("phone");
    args.push(("relay", text(&relay.url())));
    if pairing {
        args.push(("pairing", Value::Bool(true)));
    }
    ok(&mut session, "open", map(&args));
    session
}

#[test]
fn closing_a_database_with_a_pairing_request_pending_stops_its_sync_and_the_next_open_syncs_once() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let laptop = runtime.block_on(support::open(1, &relay.url()));
    support::now(laptop.spaces().create()).unwrap();
    runtime.block_on(support::synced(&laptop));
    let identity = laptop.account().identity().unwrap();
    let mut following = Bridge::new();
    following.adopt(laptop, crate::bridge::asks::Asks::default());
    ok(&mut following, "account.followPairingRequests", map(&[]));

    let dir = Dir::new("pairing-close");
    let databases = Databases::with_key_files(&dir.0);
    let mut pairing = phone(&databases, &relay, true);
    let first = loop_of(&pairing);
    let mut seen = Vec::new();
    let request = posted(&mut pairing, &identity, &mut seen);
    ok(
        &mut pairing,
        "account.pairingCompleted",
        map(&[("request", field(&request, "request").unwrap().clone())]),
    );
    ok(&mut pairing, "close", map(&[]));

    let start = Instant::now();
    while !stopped(first) {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "loop {first} still syncs after close"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let main = phone(&databases, &relay, false);
    let second = loop_of(&main);
    assert_ne!(first, second);
    assert!(!stopped(second), "the new loop stopped");
}

/// A Rust device waiting to be paired, which reaches `relay` directly,
/// not through its proxy.
fn device_of(runtime: &tokio::runtime::Runtime, relay: &LocalRelay) -> crate::db::Db {
    runtime
        .block_on(crate::db::Db::open(
            crate::db::OpenOptions::new(super::LOCK)
                .in_memory()
                .relay(&format!("ws://{}", relay.addr))
                .pairing(),
        ))
        .unwrap()
}

/// Whether `db` lists a device other than itself among the members of
/// `space`.
fn holds_another_device(db: &crate::db::Db, space: crate::SpaceId) -> bool {
    let space = support::now(db.spaces().get(space)).expect("the space");
    support::now(space.members().list())
        .expect("its members")
        .iter()
        .any(|member| !member.is_self && member.kind == crate::members::MemberKind::Device)
}

#[test]
fn a_close_after_the_relay_took_the_answer_still_adds_the_device_to_the_spaces() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let laptop = runtime.block_on(support::open(1, &relay.url()));
    let project = support::now(laptop.spaces().create()).unwrap().id();
    runtime.block_on(support::synced(&laptop));
    let identity = laptop.account().identity().unwrap();
    // The test keeps a handle of its own on the laptop's database, to see
    // what the call did after the session closed it.
    let mut session = Bridge::new();
    session.adopt(laptop.clone(), crate::bridge::asks::Asks::default());
    // The phone reaches the relay directly; the laptop through the proxy,
    // which from now on holds back what goes each way by two seconds.
    let phone = device_of(&runtime, &relay);
    let wait = runtime
        .block_on(phone.account().wait_for_pairing(&identity))
        .unwrap();
    // The laptop follows the mailbox before the proxy slows down: a
    // request of another device goes up only once the relay holds the
    // follow, and the laptop lists it once the relay confirmed it.
    ok(&mut session, "account.followPairingRequests", map(&[]));
    let other = device_of(&runtime, &relay);
    let start = Instant::now();
    let _posted = loop {
        match runtime.block_on(other.account().request_pairing(&identity)) {
            Ok(request) => break request,
            Err(_) if start.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("{error:?}"),
        }
    };
    listed(&session, 1, &mut Vec::new());
    relay.proxy.slow(Duration::from_secs(2));

    let scanned = text(&support::now(phone.invitation()).to_string());
    ok(
        &mut session,
        "account.pairThroughRelay",
        map(&[("kind", text("device")), ("invitation", scanned)]),
    );
    // The phone holds its answer: the relay took it. The relay's answer
    // to the laptop is still on its way, held back by the proxy, so the
    // add has not run yet.
    runtime.block_on(wait.completed()).unwrap();
    assert!(
        !holds_another_device(&laptop, project),
        "added before the answer"
    );
    ok(&mut session, "close", map(&[]));

    let start = Instant::now();
    while !holds_another_device(&laptop, project) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the phone holds its answer, and the close left it in no space"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
