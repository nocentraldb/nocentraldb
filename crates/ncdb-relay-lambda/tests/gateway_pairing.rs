//! RFC 0019, "In the protocol", behind the local stand-in for API Gateway:
//! the Lambda handler serves an account's pairing mailbox as the WebSocket
//! server does (`crates/ncdb-relay-server/tests/pairing.rs`), keeping which
//! mailbox a connection follows in its connections store between
//! invocations (NOC-731). On AWS no timer runs between invocations, so a
//! request that lapsed closes for the followers when the relay next reads
//! its mailbox (RFC 0019, "In the backend"): at a pairing call to it, or at
//! a follower's ping, and no other mailbox is read (NOC-965).

#[path = "../../ncdb-relay-server/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};

use ncdb_core::cbor::Value;
use ncdb_core::ids::MemberId;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::store::pairing::{NewPairing, Opened, PairingStore, RequestId};
use ncdb_relay::{Config, Relay};
use ncdb_relay_lambda::harness::Gateway;
use support::mailbox::*;
use support::space::account;
use support::*;

/// The account's phone, which follows the mailbox.
const PHONE: u8 = 1;
/// The account's laptop, which also follows it.
const LAPTOP: u8 = 2;
/// The new device.
const NEW: u8 = 10;

/// The relay's clock in the lapse test, in milliseconds.
static NOW: AtomicU64 = AtomicU64::new(1_700_000_000_000);

fn now() -> u64 {
    NOW.load(Ordering::SeqCst)
}

/// A gateway whose relay serves the account's mailbox, on the clock
/// `clock`.
async fn serving_with(clock: fn() -> u64) -> (SocketAddr, TempDir) {
    let dir = TempDir::new();
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let mut config = Config::new(BTreeSet::from([
        account().verifying_key().to_bytes(),
        identity(),
    ]));
    config.clock = clock;
    let gateway = Gateway::bind("127.0.0.1:0", Relay::new(store, config), RELAY_ID)
        .await
        .expect("the gateway binds");
    let addr = gateway.local_addr().expect("an address");
    tokio::spawn(gateway.run());
    (addr, dir)
}

/// The system clock in milliseconds.
fn system() -> u64 {
    ncdb_relay_lambda::contract::now()
}

async fn serving() -> (SocketAddr, TempDir) {
    serving_with(system).await
}

#[tokio::test(flavor = "multi_thread")]
async fn one_scan_the_answer_reaches_the_waiting_device() {
    let (addr, _dir) = serving().await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, _) = post(&mut new, &wait(1), 1).await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    // A wait is never shown to the account's devices.
    phone.quiet(200).await;
    assert_ok(&phone.ask(&send(2, NEW, 7)).await, 2);
    let answer = new.recv().await;
    assert_eq!(kind(&answer), "pairing-answer", "{answer:?}");
    assert_eq!(keys(&answer), [1, 3, 4], "sent live: no request id");
    assert_eq!(bytes(field(&answer, 3)), id);
    assert_eq!(bytes(field(&answer, 4)), [7; 398]);
    assert_eq!(
        phone.ask(&send(3, NEW, 7)).await,
        error(Some(3), "unknown_request")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_scan_the_request_reaches_every_follower_and_closes_for_all() {
    let (addr, _dir) = serving().await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let mailbox = |req| {
        message(
            "mailbox",
            Some(req),
            &[(3, Value::Bytes(identity().to_vec()))],
        )
    };
    assert_eq!(
        new.ask(&mailbox(1)).await,
        error(Some(1), "unknown_mailbox")
    );
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let fetched = new.ask(&mailbox(2)).await;
    assert_eq!(kind(&fetched), "mailbox", "{fetched:?}");
    assert_eq!(bytes(field(&fetched, 4)), record().encode());

    let (id, until) = post(&mut new, &request(3, 5), 3).await;
    let live = phone.recv().await;
    assert_eq!(kind(&live), "pairing-request", "{live:?}");
    assert_eq!(keys(&live), [1, 3, 4, 5, 6, 7]);
    assert_eq!(bytes(field(&live, 3)), id);
    assert_eq!(bytes(field(&live, 4)), member(NEW));
    assert_eq!(uint(field(&live, 6)), until);
    assert_eq!(bytes(field(&live, 7)), [5; 317]);

    // A device that follows later receives each open request after its ok.
    // The live copy of a request whose post is still under way may reach it
    // too, before or after the ok, since it is listed before it is answered.
    let (mut laptop, _) = Client::member(addr, LAPTOP).await;
    follows_past(&mut laptop, 1, LAPTOP, &id).await;
    let replayed = laptop.recv().await;
    assert_eq!(kind(&replayed), "pairing-request");
    assert_eq!(bytes(field(&replayed, 3)), id);

    // An answer needs the phone's challenge, which closes the request for
    // the laptop.
    assert_ok(
        &ask_past(&mut phone, &challenge(5, &id, [3, 17]), &id).await,
        5,
    );
    assert_eq!(kind(&new.recv().await), "pairing-challenge");
    assert_closed(&recv_past(&mut laptop, &id).await, &id, "challenged");
    assert_ok(
        &ask_past(&mut phone, &answer(2, &id, Some(9)), &id).await,
        2,
    );
    let reached = new.recv().await;
    assert_eq!(kind(&reached), "pairing-answer");
    assert_eq!(bytes(field(&reached, 4)), [9; 398]);
    assert_closed(&recv_past(&mut phone, &id).await, &id, "answered");
    assert_closed(&recv_past(&mut laptop, &id).await, &id, "answered");

    // A device that reconnected asks what became of its request.
    let (mut again, _) = Client::member(addr, NEW).await;
    let status = again.ask(&about("pairing-status", 1, &id)).await;
    assert_eq!(kind(&status), "pairing-answer");
    assert_eq!(keys(&status), [1, 2, 3, 4]);
    assert_eq!(bytes(field(&status, 4)), [9; 398]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_decline_and_a_withdrawal_close_the_request_for_the_followers() {
    let (addr, _dir) = serving().await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, until) = post(&mut new, &request(1, 5), 1).await;
    assert_eq!(kind(&phone.recv().await), "pairing-request");
    let status = new.ask(&about("pairing-status", 2, &id)).await;
    assert_eq!(kind(&status), "pairing-posted");
    assert_eq!(uint(field(&status, 4)), until);

    assert_ok(&ask_past(&mut phone, &answer(2, &id, None), &id).await, 2);
    let declined = new.recv().await;
    assert_eq!(kind(&declined), "pairing-answer");
    assert_eq!(keys(&declined), [1, 3], "a decline carries no bytes");
    assert_closed(&recv_past(&mut phone, &id).await, &id, "declined");

    let (other, _) = post(&mut new, &request(3, 6), 3).await;
    assert_eq!(kind(&recv_past(&mut phone, &id).await), "pairing-request");
    assert_ok(&new.ask(&about("withdraw-pairing", 4, &other)).await, 4);
    assert_closed(&recv_past(&mut phone, &id).await, &other, "withdrawn");
    assert_eq!(
        new.ask(&about("pairing-status", 5, &other)).await,
        error(Some(5), "unknown_request")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_follower_answers_and_unfollowing_ends_it() {
    let (addr, _dir) = serving().await;
    let (mut new, _) = Client::member(addr, NEW).await;
    post(&mut new, &wait(1), 1).await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    assert_eq!(
        phone.ask(&send(1, NEW, 7)).await,
        error(Some(1), "not_allowed")
    );
    follows(&mut phone, 2, PHONE).await;
    assert_ok(
        &phone.ask(&message("unfollow-mailbox", Some(3), &[])).await,
        3,
    );
    assert_eq!(
        phone.ask(&send(4, NEW, 7)).await,
        error(Some(4), "not_allowed")
    );
    let (mut other, _) = Client::member(addr, NEW + 1).await;
    post(&mut other, &request(1, 5), 1).await;
    phone.quiet(200).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_mailbox_answers_rate_limited_with_a_retry_after() {
    let (addr, _dir) = serving().await;
    for n in 0..8 {
        let (mut waiting, _) = Client::member(addr, NEW + n).await;
        post(&mut waiting, &wait(1), 1).await;
    }
    let (mut ninth, _) = Client::member(addr, NEW + 8).await;
    let refused = ninth.ask(&wait(1)).await;
    assert_eq!(text(field(&refused, 3)), "rate_limited", "{refused:?}");
    let retry = uint(field(&refused, 4));
    assert!((595..=600).contains(&retry), "{retry} seconds");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_request_closes_for_the_followers_when_the_mailbox_is_next_read() {
    let (addr, _dir) = serving_with(now).await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, until) = post(&mut new, &request(1, 5), 1).await;
    assert_eq!(kind(&phone.recv().await), "pairing-request");

    NOW.store(until, Ordering::SeqCst);
    assert_eq!(
        new.ask(&about("pairing-status", 2, &id)).await,
        error(Some(2), "unknown_request")
    );
    // Its member posts again: the relay reads the mailbox, deletes what
    // lapsed and tells the followers, then posts the new request.
    let (again, _) = post(&mut new, &request(3, 6), 3).await;
    assert_closed(&phone.recv().await, &id, "lapsed");
    let live = phone.recv().await;
    assert_eq!(kind(&live), "pairing-request");
    assert_eq!(bytes(field(&live, 3)), again);
}

/// The relay's clock in the ping test, apart from the other tests' clocks,
/// which run at the same time.
static PING_NOW: AtomicU64 = AtomicU64::new(1_700_000_000_000);

fn ping_now() -> u64 {
    PING_NOW.load(Ordering::SeqCst)
}

/// Waits until the relay has handled all that `client` sent before: the
/// stand-in for API Gateway hands a connection's messages to the handler
/// one at a time, so the `pong` comes once the follow has ended, with its
/// sweep and its replay, which it does after its `ok` (NOC-807).
async fn settled(client: &mut Client, req: u64) {
    client.send(&message("ping", Some(req), &[])).await;
    assert_eq!(client.recv().await, message("pong", Some(req), &[]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_request_closes_for_a_follower_at_its_next_ping() {
    let (addr, _dir) = serving_with(ping_now).await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    // Else the follow's replay could send the request a second time, and
    // its sweep could close it, before the pong (NOC-1028).
    settled(&mut phone, 90).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, until) = post(&mut new, &request(1, 5), 1).await;
    assert_eq!(kind(&phone.recv().await), "pairing-request");

    // Nobody pairs again. The phone's connection is idle, so it pings
    // within 5 minutes (RFC 0007, "Liveness"): the relay answers, then
    // reads the mailbox it follows and tells it that the request lapsed.
    PING_NOW.store(until, Ordering::SeqCst);
    phone.send(&message("ping", Some(2), &[])).await;
    assert_eq!(phone.recv().await, message("pong", Some(2), &[]));
    assert_closed(&phone.recv().await, &id, "lapsed");
}

/// The relay's clock in the test of another mailbox.
static OTHER_NOW: AtomicU64 = AtomicU64::new(1_700_000_000_000);

fn other_now() -> u64 {
    OTHER_NOW.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_call_reads_its_own_mailbox_and_no_other() {
    let (addr, dir) = serving_with(other_now).await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    // A wait for another account, which lapses in a second.
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let other = NewPairing {
        id: RequestId([0x77; 16]),
        identity: [0x77; 32],
        member: MemberId([0x77; 32]),
        posted_at: other_now(),
        until: other_now() + 1_000,
        sealed: None,
    };
    let opened = store.open_pairing(other.clone(), other_now()).await;
    assert_eq!(opened.expect("the store opens it"), Opened::Opened);

    // Once it lapsed, a request to the account's mailbox reads that
    // mailbox only: the other one keeps its lapsed wait, which a read at
    // an earlier time still finds.
    OTHER_NOW.store(other.until, Ordering::SeqCst);
    let (mut new, _) = Client::member(addr, NEW).await;
    post(&mut new, &request(1, 5), 1).await;
    let kept = store.pairing(other.id, other.posted_at).await;
    assert!(kept.expect("the store reads").is_some());
}
