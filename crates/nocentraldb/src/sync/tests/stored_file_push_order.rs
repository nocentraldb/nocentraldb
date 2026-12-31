//! The push of changes that name stored files (RFC 0022, "Without a
//! relay", "Pushing when a file waits"; NOC-1097): changes go up in local
//! order, and each only once its own file went up. An earlier change whose
//! file is up does not wait for the file of a later one, also when a push
//! begins while both files wait, as after a connection that ended.

use std::time::Duration;

use super::super::http_faults::Mode;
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
    eventually("A's push stops once the first file went up", || {
        stopped(&a) > 0
    })
    .await;
    assert!(committed(&relay, space.id(), &first).await);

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
