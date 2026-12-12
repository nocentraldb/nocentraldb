//! The bridge's events of a database that another handle of the same file
//! syncs (NOC-914): when that handle's push is confirmed, the status and
//! durability events of this one report the new unconfirmed count soon
//! after, though nothing changed through this handle.

use std::time::{Duration, Instant};

use ncdb_core::cbor::Value;

use super::{field, taken};
use crate::bridge::{Bridge, asks};
use crate::sync::tests::beside::{offline, open_at, write};
use crate::sync::tests::support::{LocalRelay, TempDir, synced};

/// The unconfirmed count that the last event of kind `kind` among
/// `events` carries in its field `report`, if one came.
fn unconfirmed(events: &[Value], kind: &str, report: &str) -> Option<u64> {
    events
        .iter()
        .rfind(|event| field(event, "event") == Some(&Value::Text(kind.into())))
        .and_then(|event| field(event, report))
        .and_then(|report| field(report, "unconfirmed"))
        .map(|count| match count {
            Value::Unsigned(count) => *count,
            other => panic!("not a count: {other:?}"),
        })
}

#[tokio::test(flavor = "multi_thread")]
async fn the_status_and_durability_events_follow_what_another_handle_confirmed() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    synced(&a).await;
    relay.proxy.cut();
    offline(&a).await;
    write(&space, "offline").await;

    let mut bridge = Bridge::new();
    let _ = bridge.adopt(open_at(&dir, None).await, asks::Asks::default());
    let events = bridge.events().expect("events once open");
    taken(&events);
    assert_eq!(bridge.db.as_ref().unwrap().sync().current().unconfirmed, 1);

    // The events wait before the first handle syncs, so only a look on
    // their own can see what it confirmed. The timeout wakes the wait
    // too, so the test bounds when the events came, not the timeout.
    let waiting = tokio::spawn(async move {
        let (mut sync, mut durability) = (None, None);
        let _ = tokio::time::timeout(Duration::from_secs(10), async {
            while sync != Some(0) || durability != Some(0) {
                events.wait().await;
                let now = taken(&events);
                sync = unconfirmed(&now, "sync", "status").or(sync);
                durability = unconfirmed(&now, "durability", "durability").or(durability);
            }
        })
        .await;
        (Instant::now(), sync, durability)
    });
    relay.proxy.restore();
    synced(&a).await;
    let confirmed = Instant::now();
    let (came, sync, durability) = waiting.await.unwrap();
    assert_eq!((sync, durability), (Some(0), Some(0)));
    assert!(
        came.saturating_duration_since(confirmed) < Duration::from_secs(2),
        "the events came {:?} after the confirmation",
        came.saturating_duration_since(confirmed)
    );
}
