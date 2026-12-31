//! The push of changes that name stored files (RFC 0022, "Without a
//! relay", "Pushing when a file waits"; NOC-1097): changes go up in local
//! order, and each only once its own file went up. An earlier change whose
//! file is up does not wait for the file of a later one, also when a push
//! begins while both files wait, as after a connection that ended.

use std::time::Duration;

use super::super::http_faults::{self, Mode};
use super::stored_files::{A, B, add, committed, lock, parts, parts_relay, received, share};
use super::support::*;
use crate::Db;
use crate::value::Value;

/// Sets whether A's pushes stop once their stored files went up.
fn stop_after_files(db: &Db, stop: bool) {
    crate::db::lock(&db.inner).loads.push_test.stop_after_files = stop;
}

fn stopped(db: &Db) -> u32 {
    crate::db::lock(&db.inner).loads.push_test.stopped
}

#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_change_whose_file_is_up_does_not_wait_for_a_later_ones_file() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;

    // The first file goes up and is committed; its change does not, as
    // when the connection ends right after.
    stop_after_files(&a, true);
    let first = add(&space, 5_000);
    let one = now(space.create("tasks", [("original", Value::from(first.clone()))]))
        .unwrap()
        .ids[0];
    // A push that ran before the file was written stops too: wait for one
    // after the file is committed.
    let start = std::time::Instant::now();
    while !(stopped(&a) > 0 && committed(&relay, space.id(), &first).await) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the first file goes up"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // A later change whose file fails on the way.
    parts(&relay, Mode::Fail);
    stop_after_files(&a, false);
    let second = add(&space, 5_000);
    let two = now(space.create("tasks", [("original", Value::from(second.clone()))]))
        .unwrap()
        .ids[0];

    eventually("B receives the first task", || {
        received(&b, space.id(), one)
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        !received(&b, space.id(), two),
        "a change goes up only after its file"
    );
    assert!(!committed(&relay, space.id(), &second).await);

    parts(&relay, Mode::Pass);
    eventually("B receives the second task", || {
        received(&b, space.id(), two)
    })
    .await;
}

/// Every part A put to `relay` so far.
fn puts(relay: &LocalRelay) -> usize {
    http_faults::puts(relay.addr.port()).len() + http_faults::puts(relay.proxy.addr.port()).len()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_waiting_for_its_file_keeps_the_backoff_and_the_status_after_an_earlier_one_went_up()
 {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    stop_after_files(&a, true);
    let first = add(&space, 5_000);
    let one = now(space.create("tasks", [("original", Value::from(first.clone()))]))
        .unwrap()
        .ids[0];
    let start = std::time::Instant::now();
    while !(stopped(&a) > 0 && committed(&relay, space.id(), &first).await) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "the first file goes up"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    parts(&relay, Mode::Fail);
    stop_after_files(&a, false);
    let second = add(&space, 5_000);
    now(space.create("tasks", [("original", Value::from(second))])).unwrap();
    eventually("B receives the first task", || {
        received(&b, space.id(), one)
    })
    .await;

    // Only the change whose file fails is left. Its retries keep doubling
    // from 100 ms, as before: about six attempts of up to three puts in
    // 4 s. A retry without a wait, or a backoff that started over because
    // the earlier change went up, puts its part every 100 ms or more often.
    let before = puts(&relay);
    tokio::time::sleep(Duration::from_secs(4)).await;
    let made = puts(&relay) - before;
    assert!(made <= 30, "{made} puts in 4 s");

    // The space's status says so: one file waits, one change is
    // unconfirmed.
    assert_eq!(space.status().current().files_waiting, 1);
    assert_eq!(a.sync().current().unconfirmed, 1);
}

/// Two tasks written while A is offline, the first with a file whose
/// upload goes through, the second with one that fails on the way on its
/// own; `later_first` says whether the
/// second file's id sorts first, as the files waiting are read by id.
async fn an_earlier_file_goes_up_beside_a_later_one_that_fails(later_first: bool) {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    let (early, late) = loop {
        let (early, late) = (add(&space, 3_000), add(&space, 3_000));
        if (late.id() < early.id()) == later_first {
            break (early, late);
        }
    };
    crate::db::lock(&a.inner)
        .loads
        .push_test
        .fails_for
        .insert(late.file_id());

    relay.proxy.cut();
    let one = now(space.create("tasks", [("original", Value::from(early.clone()))]))
        .unwrap()
        .ids[0];
    let two = now(space.create("tasks", [("original", Value::from(late))]))
        .unwrap()
        .ids[0];
    relay.proxy.restore();

    eventually("B receives the first task", || {
        received(&b, space.id(), one)
    })
    .await;
    assert!(committed(&relay, space.id(), &early).await);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        !received(&b, space.id(), two),
        "a change goes up only after its file"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_file_goes_up_beside_a_later_one_that_fails_whose_id_sorts_first() {
    an_earlier_file_goes_up_beside_a_later_one_that_fails(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_file_goes_up_beside_a_later_one_that_fails_whose_id_sorts_last() {
    an_earlier_file_goes_up_beside_a_later_one_that_fails(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_that_asks_to_slow_down_is_not_asked_for_every_other_file() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let b = open_with(B, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    share(&a, &b, &space).await;
    crate::db::lock(&a.inner).loads.push_test.rate_limited = true;

    // Twenty files wait, written while A is offline.
    relay.proxy.cut();
    for _ in 0..20 {
        let file = add(&space, 1_000);
        now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    }
    relay.proxy.restore();
    eventually("A asks for an upload", || {
        crate::db::lock(&a.inner).loads.push_test.asked > 0
    })
    .await;
    tokio::time::sleep(Duration::from_secs(4)).await;

    // A relay that answers `rate_limited` is not asked for the nineteen
    // others: one request per attempt, and the attempts wait as before.
    let asked = crate::db::lock(&a.inner).loads.push_test.asked;
    assert!(asked <= 12, "{asked} upload requests in 4 s");
}
