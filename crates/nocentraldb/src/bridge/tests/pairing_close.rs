//! A session that closes its database ends the pairing calls it started
//! (NOC-1060): a call that waits for a pairing request to complete holds
//! the database, so before this the database stayed open, and kept
//! syncing, until the request lapsed, 10 minutes later, and the next open
//! of the same name synced in a second loop beside it.

use std::time::{Duration, Instant};

use ncdb_core::cbor::Value;

use super::pairing_mailbox::{posted, runtime};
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
