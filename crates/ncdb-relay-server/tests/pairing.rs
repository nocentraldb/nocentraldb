//! RFC 0019, "In the protocol", over a real socket: the two ways to pair
//! through an account's mailbox, as the RFC's flows draw them, and what the
//! devices that follow the mailbox learn when a request closes.

mod support;

use ncdb_core::cbor::Value;
use support::mailbox::*;
use support::*;

/// The account's phone, which follows the mailbox.
const PHONE: u8 = 1;
/// The account's laptop, which also follows it.
const LAPTOP: u8 = 2;
/// The new device.
const NEW: u8 = 10;

async fn serving() -> (std::net::SocketAddr, TempDir) {
    server_serving(identity(), |_| {}, |server| server).await
}

#[tokio::test(flavor = "multi_thread")]
async fn one_scan_the_answer_reaches_the_waiting_device() {
    let (addr, _dir) = serving().await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, until) = post(&mut new, &wait(1), 1).await;
    assert_eq!(id.len(), 16);
    assert!(until > 1_700_000_000_000);

    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    // A wait is never shown to the account's devices.
    phone.quiet(200).await;
    let sent = phone.ask(&send(2, NEW, 7)).await;
    assert_ok(&sent, 2);

    let answer = new.recv().await;
    assert_eq!(kind(&answer), "pairing-answer", "{answer:?}");
    assert_eq!(keys(&answer), [1, 3, 4], "sent live: no request id");
    assert_eq!(bytes(field(&answer, 3)), id);
    assert_eq!(bytes(field(&answer, 4)), [7; 398]);

    // A second answer finds no open wait.
    let again = phone.ask(&send(3, NEW, 7)).await;
    assert_eq!(again, error(Some(3), "unknown_request"));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_scan_the_request_reaches_every_follower_and_closes_for_all() {
    let (addr, _dir) = serving().await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let mailbox = message(
        "mailbox",
        Some(1),
        &[(3, Value::Bytes(identity().to_vec()))],
    );
    assert_eq!(
        new.ask(&mailbox).await,
        error(Some(1), "unknown_mailbox"),
        "no device published the record yet"
    );
    assert_eq!(
        new.ask(&request(2, 5)).await,
        error(Some(2), "unknown_mailbox")
    );

    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let fetched = new
        .ask(&message(
            "mailbox",
            Some(3),
            &[(3, Value::Bytes(identity().to_vec()))],
        ))
        .await;
    assert_eq!(kind(&fetched), "mailbox", "{fetched:?}");
    assert_eq!(bytes(field(&fetched, 3)), identity());
    assert_eq!(bytes(field(&fetched, 4)), record().encode());

    let (id, until) = post(&mut new, &request(4, 5), 4).await;
    let live = phone.recv().await;
    assert_eq!(kind(&live), "pairing-request", "{live:?}");
    assert_eq!(keys(&live), [1, 3, 4, 5, 6, 7]);
    assert_eq!(bytes(field(&live, 3)), id);
    assert_eq!(bytes(field(&live, 4)), member(NEW));
    assert_eq!(uint(field(&live, 6)), until);
    assert!(uint(field(&live, 5)) < until);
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
    let answered = ask_past(&mut phone, &answer(2, &id, Some(9)), &id).await;
    assert_ok(&answered, 2);
    let reached = new.recv().await;
    assert_eq!(kind(&reached), "pairing-answer");
    assert_eq!(keys(&reached), [1, 3, 4]);
    assert_eq!(bytes(field(&reached, 4)), [9; 398]);
    assert_closed(&recv_past(&mut phone, &id).await, &id, "answered");
    assert_closed(&recv_past(&mut laptop, &id).await, &id, "answered");
    assert_eq!(
        ask_past(&mut laptop, &answer(2, &id, None), &id).await,
        error(Some(2), "unknown_request")
    );

    // A device that reconnected asks what became of its request.
    let (mut again, _) = Client::member(addr, NEW).await;
    let status = again.ask(&about("pairing-status", 1, &id)).await;
    assert_eq!(kind(&status), "pairing-answer");
    assert_eq!(keys(&status), [1, 2, 3, 4]);
    assert_eq!(bytes(field(&status, 4)), [9; 398]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_reaches_a_follower_twice_still_closes_for_it() {
    let (addr, _dir) = serving().await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let (id, _) = post(&mut new, &request(1, 5), 1).await;
    assert_eq!(kind(&phone.recv().await), "pairing-request");
    // Following again replays the open request, so the phone holds it a
    // second time: the state a request posted while a device starts to
    // follow leaves it in, since the device is listed before it reads the
    // open requests.
    follows(&mut phone, 2, PHONE).await;

    assert_ok(
        &ask_past(&mut phone, &challenge(4, &id, [3, 17]), &id).await,
        4,
    );
    let answered = ask_past(&mut phone, &answer(3, &id, Some(9)), &id).await;
    assert_ok(&answered, 3);
    assert_closed(&recv_past(&mut phone, &id).await, &id, "answered");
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
async fn a_follower_must_show_its_own_device_certificate() {
    let (addr, _dir) = serving().await;
    let (mut laptop, _) = Client::member(addr, LAPTOP).await;
    assert_eq!(
        laptop.ask(&follow(1, PHONE)).await,
        error(Some(1), "not_allowed")
    );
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
    assert_eq!(kind(&refused), "error");
    assert_eq!(text(field(&refused, 3)), "rate_limited");
    let retry = uint(field(&refused, 4));
    assert!((595..=600).contains(&retry), "{retry} seconds");
}

#[tokio::test(flavor = "multi_thread")]
async fn sealed_bytes_of_another_length_are_malformed() {
    let (addr, _dir) = serving().await;
    let (mut phone, _) = Client::member(addr, PHONE).await;
    follows(&mut phone, 1, PHONE).await;
    let (mut new, _) = Client::member(addr, NEW).await;
    let short = message(
        "request-pairing",
        Some(1),
        &[
            (3, Value::Bytes(identity().to_vec())),
            (4, Value::Bytes(vec![5; 300])),
        ],
    );
    assert_eq!(new.ask(&short).await, error(Some(1), "malformed"));
}
