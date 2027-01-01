//! What ends a part of a stored file while it goes up (NOC-1106): a part
//! natively waits up to a long idle on a slow line, so a pause and a close
//! must not wait for it. Both drop the put where it waits; it does not go
//! on once its hold is let go.

use super::super::http_faults::{self, Mode};
use super::stored_files::{A, add, held, lock, parts, parts_relay};
use super::support::*;
use crate::value::Value;

/// How many puts to `relay` ended, at whichever of its ports.
fn ended(relay: &LocalRelay) -> usize {
    http_faults::puts(relay.addr.port()).len() + http_faults::puts(relay.proxy.addr.port()).len()
}

/// Long enough for a held put that still waits to go on and end.
async fn a_while() {
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_drops_a_part_that_is_going_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Hold);
    let file = add(&space, 3_000);
    now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    eventually("A puts the part", || held(&relay) > 0).await;

    now(a.sync().pause());
    parts(&relay, Mode::Pass);
    a_while().await;
    assert_eq!(ended(&relay), 0, "the paused put does not go on");

    now(a.sync().resume());
    eventually("the file goes up after the resume", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert!(ended(&relay) > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_drops_a_part_that_is_going_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Hold);
    let file = add(&space, 3_000);
    now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    eventually("A puts the part", || held(&relay) > 0).await;

    drop(space);
    drop(a);
    parts(&relay, Mode::Pass);
    a_while().await;
    assert_eq!(
        ended(&relay),
        0,
        "the put of a closed database does not go on"
    );
}
