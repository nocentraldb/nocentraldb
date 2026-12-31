//! The look on the timer of the bridge's events reads every report again
//! (NOC-1105): a change of state that no notify announced still reaches
//! the page within that look, as it did before the events read a status
//! only after a notify or a new data version.

use std::str::FromStr;
use std::time::Duration;

use ncdb_core::cbor::Value;

use super::{field, map, ok, opened, taken, text};

#[tokio::test(flavor = "multi_thread")]
async fn a_change_without_a_notify_comes_through_the_look_on_the_timer() {
    let mut bridge = opened();
    let space = ok(&mut bridge, "spaces.create", map(&[]));
    ok(
        &mut bridge,
        "space.status",
        map(&[("space", space.clone())]),
    );
    let events = bridge.events().expect("an open database");
    taken(&events);
    taken(&events);

    // The quota refusal, set without the notify that every product path
    // sends: only a look that reads everything again can see it.
    let id = crate::SpaceId::from_str(super::as_text(&space)).unwrap();
    bridge.db.as_ref().unwrap().lock().loads.quota.insert(id.0);

    let waited = tokio::time::timeout(Duration::from_secs(5), events.wait()).await;
    assert!(waited.is_ok(), "the look on the timer saw the change");
    let quota = taken(&events).into_iter().find_map(|message| {
        (field(&message, "event") == Some(&text("spaceStatus")))
            .then(|| field(field(&message, "status").unwrap(), "fileQuota").cloned())
            .flatten()
    });
    assert_eq!(quota, Some(Value::Bool(true)), "the take after it sends it");
}
