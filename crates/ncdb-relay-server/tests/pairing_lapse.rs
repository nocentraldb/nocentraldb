//! RFC 0019, "How long a request lives", over a real socket: a request
//! lapses 10 minutes after the relay accepted it, by the relay's clock. The
//! server then deletes it, and the devices that follow the mailbox learn
//! that it closed with the reason `"lapsed"`.

mod support;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use support::mailbox::*;
use support::*;

/// The relay's clock in this test, in milliseconds.
static NOW: AtomicU64 = AtomicU64::new(1_700_000_000_000);

fn now() -> u64 {
    NOW.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lapsed_request_closes_for_the_followers_and_is_gone() {
    let (addr, _dir) = server_serving(
        identity(),
        |config| config.clock = now,
        |server| server.with_sweep_every(Duration::from_millis(20)),
    )
    .await;
    let (mut phone, _) = Client::member(addr, 1).await;
    follows(&mut phone, 1, 1).await;
    let (mut new, _) = Client::member(addr, 10).await;
    let (id, until) = post(&mut new, &request(1, 5), 1).await;
    assert_eq!(until, 1_700_000_000_000 + 10 * 60 * 1000);
    assert_eq!(kind(&phone.recv().await), "pairing-request");

    // The phone was listed among the followers before it read the open
    // requests, so the request may reach it a second time, replayed
    // (RFC 0019, "In the protocol"; NOC-807).
    NOW.store(until - 1, Ordering::SeqCst);
    quiet_past(&mut phone, 200, &id).await;
    NOW.store(until, Ordering::SeqCst);
    assert_closed(&recv_past(&mut phone, &id).await, &id, "lapsed");
    assert_eq!(
        new.ask(&about("pairing-status", 2, &id)).await,
        error(Some(2), "unknown_request")
    );
    // Its member may post again.
    post(&mut new, &request(3, 5), 3).await;
}
