//! A relay that does not know a change's suite refuses it with
//! `unsupported_suite`; the member keeps the change and pushes it again
//! to the relay once it is upgraded (RFC 0007, "The errors"; NOC-87,
//! NOC-844). The relay names no version of its own, so the member pushes
//! such a change again on each new connection: the first connection to
//! the upgraded relay carries it.

use super::fake::{FakeRelay, Trouble};
use super::support::*;
use crate::value::Value;

const ME: Who = 1;

#[tokio::test(flavor = "multi_thread")]
async fn a_change_refused_with_unsupported_suite_reaches_the_relay_once_it_is_upgraded() {
    // The relay before its upgrade refuses every change it is pushed.
    let old = FakeRelay::start(Trouble::RejectPush("unsupported_suite")).await;
    let upgraded = LocalRelay::start().await;
    upgraded.proxy.lead_to(old.addr);
    let db = open(ME, &upgraded.url()).await;
    let space = db.spaces().create().await.unwrap();
    let written = space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("a new suite"))])?;
            Ok(())
        })
        .await
        .unwrap();
    eventually("the old relay refused every change", || {
        let status = db.sync().current();
        status.unconfirmed == 0 && status.refused > 0
    })
    .await;

    // The relay is upgraded: a redeploy ends every connection, and the
    // member's next one reaches the upgraded relay.
    upgraded.proxy.cut();
    upgraded.proxy.lead_to(upgraded.addr);
    upgraded.proxy.restore();
    eventually("no change stays refused", || {
        db.sync().current().refused == 0
    })
    .await;
    synced(&db).await;
    let log = upgraded.log(space.id().0).await;
    assert!(
        log.contains(&written.change.0),
        "the change reached the relay"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_epoch_learned_from_epoch_changed_pushes_again_what_an_unsupported_suite_refused() {
    // The relay refuses every change it is pushed, then answers the
    // subscription with `epoch_changed`: it was restored, and upgraded,
    // while the member was connected.
    let old = FakeRelay::start(Trouble::RejectThenEpochChanged("unsupported_suite")).await;
    let upgraded = LocalRelay::start().await;
    upgraded.proxy.lead_to(old.addr);
    let db = open(ME, &upgraded.url()).await;
    let space = db.spaces().create().await.unwrap();
    let written = space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("a new suite"))])?;
            Ok(())
        })
        .await
        .unwrap();
    eventually("the old relay refused every change", || {
        db.sync().current().refused > 0
    })
    .await;
    eventually("epoch_changed ended the connection", || {
        old.connections() > 1
    })
    .await;

    // The proxy cuts nothing: the member connects again because of
    // `epoch_changed`, and one of its next connections reaches the
    // upgraded relay.
    upgraded.proxy.lead_to(upgraded.addr);
    eventually("no change stays refused", || {
        db.sync().current().refused == 0
    })
    .await;
    synced(&db).await;
    let log = upgraded.log(space.id().0).await;
    assert!(
        log.contains(&written.change.0),
        "the change reached the relay"
    );
}
