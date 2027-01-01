//! RFC 0019, "The challenge" and "In the protocol", behind the local
//! stand-in for API Gateway: the Lambda handler takes a request's first
//! challenge, sends the positions to the new device and closes the request
//! for the other followers as the WebSocket server does
//! (`crates/ncdb-relay-server/tests/pairing_challenge.rs`), finding the
//! challenger's connections in its connections store.

#[path = "../../ncdb-relay-server/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;

use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{Config, Relay};
use ncdb_relay_lambda::harness::Gateway;
use support::mailbox::*;
use support::space::account;
use support::*;

/// The account's phone, which challenges.
const PHONE: u8 = 1;
/// The account's laptop, which also follows the mailbox.
const LAPTOP: u8 = 2;
/// The new device.
const NEW: u8 = 10;

/// A gateway whose relay serves the account's mailbox.
async fn serving() -> (std::net::SocketAddr, TempDir) {
    let dir = TempDir::new();
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let config = Config::new(BTreeSet::from([
        account().verifying_key().to_bytes(),
        identity(),
    ]));
    let gateway = Gateway::bind("127.0.0.1:0", Relay::new(store, config), RELAY_ID)
        .await
        .expect("the gateway binds");
    let addr = gateway.local_addr().expect("an address");
    tokio::spawn(gateway.run());
    (addr, dir)
}

fn positions(message: &ncdb_core::cbor::Value, key: u64) -> Vec<u64> {
    match field(message, key) {
        ncdb_core::cbor::Value::Array(items) => items.iter().map(uint).collect(),
        other => panic!("not an array: {other:?}"),
    }
}

/// Waits until the relay has handled all that `client` sent before. The
/// gateway answers `follow-mailbox` with `ok` before it replays the open
/// requests (RFC 0019, "In the protocol"; NOC-807), so a request posted
/// right after the `ok` could reach the follower twice, live and replayed,
/// in either order. The stand-in for API Gateway hands a connection's
/// messages to the handler one at a time, so the `pong` comes once the
/// follow, with its replay, has ended (NOC-1015).
async fn settled(client: &mut Client, req: u64) {
    client.send(&message("ping", Some(req), &[])).await;
    assert_eq!(client.recv().await, message("pong", Some(req), &[]));
}

/// The phone and the laptop follow, and the new device posted a request
/// that both received once: its id.
async fn posted(addr: std::net::SocketAddr) -> (Client, Client, Client, Vec<u8>) {
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    settled(&mut phone, 90).await;
    let (mut laptop, _) = Client::member(addr, LAPTOP).await;
    follows(&mut laptop, 1, LAPTOP).await;
    settled(&mut laptop, 90).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, _) = post(&mut new, &request(1, 5), 1).await;
    assert_eq!(kind(&phone.recv().await), "pairing-request");
    assert_eq!(kind(&laptop.recv().await), "pairing-request");
    (phone, laptop, new, id)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_challenge_reaches_the_new_device_and_closes_the_request_for_the_others() {
    let (addr, _dir) = serving().await;
    let (mut phone, mut laptop, mut new, id) = posted(addr).await;

    assert_ok(&phone.ask(&challenge(2, &id, [3, 17])).await, 2);
    let live = new.recv().await;
    assert_eq!(kind(&live), "pairing-challenge", "{live:?}");
    assert_eq!(keys(&live), [1, 3, 4], "sent live: no request id");
    assert_eq!(bytes(field(&live, 3)), id);
    assert_eq!(positions(&live, 4), [3, 17]);
    assert_closed(&laptop.recv().await, &id, "challenged");
    // The challenger keeps it.
    phone.quiet(200).await;

    // A device that reconnected reads the positions.
    let (mut again, _) = Client::member(addr, NEW).await;
    let status = again.ask(&about("pairing-status", 1, &id)).await;
    assert_eq!(kind(&status), "pairing-posted", "{status:?}");
    assert_eq!(keys(&status), [1, 2, 3, 4, 5]);
    assert_eq!(positions(&status, 5), [3, 17]);

    // Neither another device nor the challenger challenges again.
    assert_eq!(
        laptop.ask(&challenge(2, &id, [1, 2])).await,
        error(Some(2), "not_allowed")
    );
    assert_eq!(
        phone.ask(&challenge(3, &id, [1, 2])).await,
        error(Some(3), "not_allowed")
    );
    new.quiet(200).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_challenger_answers_and_an_answer_needs_a_challenge() {
    let (addr, _dir) = serving().await;
    let (mut phone, mut laptop, mut new, id) = posted(addr).await;
    assert_eq!(
        phone.ask(&answer(2, &id, Some(9))).await,
        error(Some(2), "not_allowed"),
        "no device challenged it"
    );
    assert_ok(&phone.ask(&challenge(3, &id, [3, 17])).await, 3);
    assert_eq!(kind(&new.recv().await), "pairing-challenge");
    assert_closed(&laptop.recv().await, &id, "challenged");
    assert_eq!(
        laptop.ask(&answer(2, &id, Some(9))).await,
        error(Some(2), "not_allowed")
    );
    assert_eq!(
        laptop.ask(&answer(3, &id, None)).await,
        error(Some(3), "not_allowed")
    );
    assert_ok(&phone.ask(&answer(4, &id, Some(9))).await, 4);
    let reached = new.recv().await;
    assert_eq!(kind(&reached), "pairing-answer");
    assert_eq!(bytes(field(&reached, 4)), [9; 398]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decline_needs_no_challenge() {
    let (addr, _dir) = serving().await;
    let (_phone, mut laptop, mut new, id) = posted(addr).await;
    assert_ok(&laptop.ask(&answer(2, &id, None)).await, 2);
    let declined = new.recv().await;
    assert_eq!(kind(&declined), "pairing-answer");
    assert_eq!(keys(&declined), [1, 3]);
}

#[tokio::test(flavor = "multi_thread")]
async fn following_again_replays_a_challenged_request_only_to_its_challenger() {
    let (addr, _dir) = serving().await;
    let (mut phone, mut laptop, mut new, id) = posted(addr).await;
    assert_ok(&phone.ask(&challenge(2, &id, [3, 17])).await, 2);
    assert_eq!(kind(&new.recv().await), "pairing-challenge");
    assert_closed(&laptop.recv().await, &id, "challenged");

    follows(&mut laptop, 2, LAPTOP).await;
    laptop.quiet(200).await;

    // Another connection of the phone's member, as after a reconnect.
    let (mut phone_again, _) = Client::member(addr, PHONE).await;
    follows(&mut phone_again, 1, PHONE).await;
    let replayed = phone_again.recv().await;
    assert_eq!(kind(&replayed), "pairing-request", "{replayed:?}");
    assert_eq!(bytes(field(&replayed, 3)), id);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_challenge_for_a_closed_request_is_unknown() {
    let (addr, _dir) = serving().await;
    let (mut phone, _laptop, mut new, id) = posted(addr).await;
    assert_ok(&phone.ask(&answer(2, &id, None)).await, 2);
    assert_eq!(kind(&new.recv().await), "pairing-answer");
    assert_closed(&recv_past(&mut phone, &id).await, &id, "declined");
    assert_eq!(
        ask_past(&mut phone, &challenge(3, &id, [3, 17]), &id).await,
        error(Some(3), "unknown_request")
    );
}
