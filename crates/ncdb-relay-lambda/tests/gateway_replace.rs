//! RFC 0019, "What the relay checks", behind the local stand-in for API
//! Gateway: the Lambda handler lets a member's new pairing request take the
//! place of its open one as the WebSocket server does
//! (`crates/ncdb-relay-server/tests/pairing_replace.rs`; owner, 2026-12-28,
//! NOC-1049), telling the followers in its connections store that the
//! first closed with the reason `"replaced"`.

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
/// The new device, whose first process ended with its request open.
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

/// The phone and the laptop follow, and the new device's first process
/// posted a request that both received: its id.
async fn first_posted(addr: std::net::SocketAddr) -> (Client, Client, Vec<u8>) {
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let (mut laptop, _) = Client::member(addr, LAPTOP).await;
    follows(&mut laptop, 1, LAPTOP).await;
    let (mut ended, _) = Client::member(addr, NEW).await;
    let (first, _) = post(&mut ended, &request(1, 5), 1).await;
    assert_eq!(kind(&phone.recv().await), "pairing-request");
    assert_eq!(kind(&laptop.recv().await), "pairing-request");
    (phone, laptop, first)
}

/// The next two messages on a follower's connection past repeats of the
/// first request: `pairing-closed` of the first with `"replaced"` and the
/// `pairing-request` of the second, in either order, since the relay sends
/// each to the followers on its own.
async fn sees_replaced(follower: &mut Client, first: &[u8], second: &[u8]) {
    let mut closed = false;
    let mut posted = false;
    while !(closed && posted) {
        let next = recv_past(follower, first).await;
        if kind(&next) == "pairing-closed" {
            assert!(!closed, "closed twice: {next:?}");
            assert_closed(&next, first, "replaced");
            closed = true;
        } else {
            assert!(!posted, "posted twice: {next:?}");
            assert_eq!(kind(&next), "pairing-request", "{next:?}");
            assert_eq!(bytes(field(&next, 3)), second);
            posted = true;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_request_replaces_the_first_for_every_follower() {
    let (addr, _dir) = serving().await;
    let (mut phone, mut laptop, first) = first_posted(addr).await;

    // Another process of the same member posts again.
    let (mut new, _) = Client::member(addr, NEW).await;
    let (second, _) = post(&mut new, &request(1, 6), 1).await;
    assert_ne!(second, first);
    sees_replaced(&mut phone, &first, &second).await;
    sees_replaced(&mut laptop, &first, &second).await;
    assert_eq!(
        new.ask(&about("pairing-status", 2, &first)).await,
        error(Some(2), "unknown_request")
    );
    assert_eq!(
        phone.ask(&challenge(2, &first, [3, 17])).await,
        error(Some(2), "unknown_request")
    );
    // A device that follows from now on sees only the second.
    let (mut late, _) = Client::member(addr, LAPTOP).await;
    follows(&mut late, 1, LAPTOP).await;
    let replayed = late.recv().await;
    assert_eq!(bytes(field(&replayed, 3)), second);
    late.quiet(200).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_second_request_is_challenged_and_accepted() {
    let (addr, _dir) = serving().await;
    let (mut phone, mut laptop, first) = first_posted(addr).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (second, _) = post(&mut new, &request(1, 6), 1).await;
    sees_replaced(&mut phone, &first, &second).await;
    sees_replaced(&mut laptop, &first, &second).await;

    assert_ok(
        &ask_past(&mut phone, &challenge(2, &second, [3, 17]), &second).await,
        2,
    );
    let challenged = new.recv().await;
    assert_eq!(kind(&challenged), "pairing-challenge", "{challenged:?}");
    assert_eq!(bytes(field(&challenged, 3)), second);
    assert_closed(
        &recv_past(&mut laptop, &second).await,
        &second,
        "challenged",
    );

    assert_ok(
        &ask_past(&mut phone, &answer(3, &second, Some(7)), &second).await,
        3,
    );
    let answered = new.recv().await;
    assert_eq!(kind(&answered), "pairing-answer", "{answered:?}");
    assert_eq!(bytes(field(&answered, 3)), second);
    assert_eq!(bytes(field(&answered, 4)), [7; 398]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_and_a_wait_replace_each_other_and_a_wait_closes_unseen() {
    let (addr, _dir) = serving().await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;

    // A wait, replaced by a request: the followers see only the request.
    let (mut ended, _) = Client::member(addr, NEW).await;
    let (waited, _) = post(&mut ended, &wait(1), 1).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (request, _) = post(&mut new, &request(1, 5), 1).await;
    let shown = phone.recv().await;
    assert_eq!(kind(&shown), "pairing-request", "{shown:?}");
    assert_eq!(bytes(field(&shown, 3)), request);
    assert_eq!(
        new.ask(&about("pairing-status", 2, &waited)).await,
        error(Some(2), "unknown_request")
    );

    // The request, replaced by a wait: the followers see it close.
    let (waiting, _) = post(&mut new, &wait(3), 3).await;
    assert_closed(&recv_past(&mut phone, &request).await, &request, "replaced");

    // The wait, replaced by another wait: nothing reaches the followers,
    // and an answer reaches the new wait.
    let (mut last, _) = Client::member(addr, NEW).await;
    let (latest, _) = post(&mut last, &wait(1), 1).await;
    assert_ne!(latest, waiting);
    phone.quiet(200).await;
    assert_ok(&phone.ask(&send(2, NEW, 7)).await, 2);
    let answer = last.recv().await;
    assert_eq!(kind(&answer), "pairing-answer", "{answer:?}");
    assert_eq!(bytes(field(&answer, 3)), latest);
}
