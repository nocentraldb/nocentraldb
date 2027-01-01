//! A part whose URL has too little time left (NOC-1106): natively too, a
//! later part of a round starts only on a URL with at least two minutes
//! left, and otherwise goes up with a fresh URL in the next round. The
//! first part of a round always starts. A part can now take minutes on a
//! slow line, and the parts of a round go up one after the other once the
//! line is slow, so a late part would otherwise send all of its bytes to a
//! URL that has run out.

use std::time::Duration;

use super::super::http_faults;
use super::stored_files::{A, add, lock, parts_relay};
use super::support::*;
use crate::value::Value;

#[tokio::test(flavor = "multi_thread")]
async fn a_later_part_whose_url_has_too_little_left_goes_up_with_a_fresh_one() {
    let relay = parts_relay().await;
    let a = open_with(A, &relay.url(), &lock()).await;
    let space = now(a.spaces().create()).unwrap();
    // Every URL reads as valid for 15 minutes and issued 14 minutes ago:
    // one minute left, too little for a later part to start on.
    crate::db::lock(&a.inner).loads.push_test.aged_urls =
        Some((Duration::from_secs(15 * 60), Duration::from_secs(14 * 60)));
    let file = add(&space, 17 * 1024 * 1024);
    now(space.create("tasks", [("original", Value::from(file))])).unwrap();
    eventually("the file of three parts goes up", || {
        space.status().current().files_waiting == 0
    })
    .await;

    let mut puts = http_faults::puts(relay.addr.port());
    puts.extend(http_faults::puts(relay.proxy.addr.port()));
    assert_eq!(puts.len(), 3, "each part started once: {puts:?}");
    assert!(puts.iter().all(|(_, went)| *went), "{puts:?}");
    let asked = crate::db::lock(&a.inner).loads.push_test.asked;
    assert!(
        asked >= 3,
        "one round per part, the first part of each: {asked}"
    );
}
