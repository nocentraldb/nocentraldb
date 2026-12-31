//! A space's stored files go up one wave at a time (NOC-1110): a session
//! asks for and puts at most as many parts as go up at once, then goes
//! back to its loop, where it reads what arrived and lets other spaces
//! push, before the next wave. Before, it asked for every waiting file of
//! the space and put all their parts before it read again, so on a slow
//! line nothing synced for as long as the whole backlog took.

use super::super::http_faults::{self, Mode};
use super::stored_files::{A, B, add, held, lock, parts, parts_relay, received, share};
use super::support::*;
use crate::value::Value;

/// More small files than go up at once: two waves of one part each.
const FILES: usize = 8;

/// One wave: as many parts as go up at once.
const WAVE: usize = 4;

/// A's files, each named by a task of its own, written to `space` while
/// A's sync is paused, so that its next push finds all of them waiting.
fn backlog(a: &crate::Db, space: &crate::Space) {
    now(a.sync().pause());
    for _ in 0..FILES {
        let file = add(space, 3_000);
        now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    }
    now(a.sync().resume());
}

/// How many puts to `relay` ended, at whichever of its ports.
fn ended(relay: &LocalRelay) -> usize {
    http_faults::puts(relay.addr.port()).len() + http_faults::puts(relay.proxy.addr.port()).len()
}

/// How many upload requests A asked.
fn asked(a: &crate::Db) -> u32 {
    crate::db::lock(&a.inner).loads.push_test.asked
}

/// Lets the parts held now go through and holds every later one.
fn next_wave_held(relay: &LocalRelay) {
    parts(relay, Mode::HoldNew);
}

#[tokio::test(flavor = "multi_thread")]
async fn at_most_one_wave_of_files_is_asked_for_at_a_time() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    // The relay holds the space, so no file is asked for before it.
    synced(&a).await;
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    assert_eq!(
        asked(&a),
        WAVE as u32,
        "only the files of one wave are asked for"
    );

    parts(&relay, Mode::Pass);
    eventually("every file goes up", || {
        space.status().current().files_waiting == 0
    })
    .await;
    assert_eq!(ended(&relay), FILES);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_another_device_arrives_between_two_waves() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    let of_b = now(b.spaces().get(space.id())).unwrap();
    let task = now(of_b.create("tasks", [("estimate", Value::from(1.0))]))
        .unwrap()
        .ids[0];
    synced(&b).await;

    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;
    eventually("B's change reaches A while the second wave is held", || {
        received(&a, space.id(), task)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_space_pushes_between_two_waves() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    let other = now(a.spaces().create()).unwrap();
    share(&a, &b, &other).await;
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    let task = now(other.create("tasks", [("estimate", Value::from(1.0))]))
        .unwrap()
        .ids[0];

    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;
    eventually("A's change in the other space reaches B", || {
        received(&b, other.id(), task)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_between_two_waves_drops_the_wave_that_goes_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;

    now(a.sync().pause());
    parts(&relay, Mode::Pass);
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(ended(&relay), WAVE, "only the first wave went up");

    now(a.sync().resume());
    eventually("every file goes up after the resume", || {
        space.status().current().files_waiting == 0
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_between_two_waves_drops_the_wave_that_goes_up() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    parts(&relay, Mode::Hold);
    backlog(&a, &space);
    eventually("the first wave is held", || held(&relay) == WAVE).await;
    next_wave_held(&relay);
    eventually("the second wave is held", || held(&relay) == FILES).await;

    drop(space);
    drop(a);
    parts(&relay, Mode::Pass);
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(ended(&relay), WAVE, "only the first wave went up");
}
