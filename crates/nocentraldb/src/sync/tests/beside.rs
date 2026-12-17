//! Two handles on one database file, in one process (NOC-913): when one
//! handle syncs and the relay confirms its changes, the other handle's
//! sync status stops counting them as unconfirmed too, whether it syncs
//! itself or not.

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::keys::{Keys, Secrets};
use crate::space::Space;
use crate::sync::Connection;
use crate::value::Value;

const ME: Who = 1;

/// The database of `ME` at `dir`, syncing with the relay at `url` when one
/// is given. Every handle at `dir` reads `ME`'s keys from one key file.
pub(crate) async fn open_at(dir: &TempDir, url: Option<&str>) -> Db {
    let key_file = dir.0.join("member.key");
    if !key_file.exists() {
        let keys = Keys::of_account(Secrets::new([ME; 32], [ME ^ 0x80; 32]), account());
        std::fs::write(&key_file, keys.encode()).unwrap();
    }
    let options = OpenOptions::new(LOCK)
        .path(dir.0.join("data"))
        .key_file(key_file);
    let options = match url {
        Some(url) => options.relay(url),
        None => options,
    };
    Db::open(options).await.expect("the test lock opens")
}

pub(crate) async fn write(space: &Space, title: &str) {
    space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from(title))])?;
            Ok(())
        })
        .await
        .unwrap();
}

pub(crate) async fn offline(db: &Db) {
    eventually("offline", || {
        db.sync().current().connection == Connection::Offline
    })
    .await;
}

/// Where the second handle connects: nowhere, or to the relay through a
/// proxy of its own, so that its sync starts only once the first handle
/// confirmed.
enum Beside {
    NoRelay,
    Relay(Proxy),
}

/// The syncing handle `a` writes a change while the relay is cut off, and
/// a second handle opens beside it, counting the change as unconfirmed.
/// The relay comes back for `a`, which syncs and confirms the change, and
/// then for the second handle: both must count 0 unconfirmed changes.
async fn round(relay: &LocalRelay, dir: &TempDir, a: &Db, space: &Space, beside: &Beside) {
    relay.proxy.cut();
    offline(a).await;
    write(space, "offline").await;
    assert_eq!(a.sync().current().unconfirmed, 1);

    let b = match beside {
        Beside::NoRelay => open_at(dir, None).await,
        Beside::Relay(proxy) => {
            proxy.cut();
            let b = open_at(dir, Some(&format!("ws://{}", proxy.addr))).await;
            offline(&b).await;
            b
        }
    };
    assert_eq!(
        b.sync().current().unconfirmed,
        1,
        "the second handle reads the log"
    );

    relay.proxy.restore();
    synced(a).await;
    if let Beside::Relay(proxy) = beside {
        proxy.restore();
    }
    eventually("the second handle counts the confirmation", || {
        b.sync().current().unconfirmed == 0
    })
    .await;
}

async fn first_handle(relay: &LocalRelay, dir: &TempDir) -> (Db, Space) {
    let a = open_at(dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    write(&space, "online").await;
    synced(&a).await;
    (a, space)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handle_without_a_relay_counts_what_the_syncing_handle_confirmed() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let (a, space) = first_handle(&relay, &dir).await;
    for _ in 0..3 {
        round(&relay, &dir, &a, &space, &Beside::NoRelay).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sync_started_after_another_handle_confirmed_counts_the_confirmation() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let (a, space) = first_handle(&relay, &dir).await;
    let beside = Beside::Relay(Proxy::start(relay.addr).await);
    // The bug showed in about 1 round in 3 in nexus-flow: run several.
    for _ in 0..5 {
        round(&relay, &dir, &a, &space, &beside).await;
    }
}

/// nexus-flow's repro (NXS-320): the first handle creates a space, and a
/// second handle that syncs opens at once, while the first pushes it. The
/// confirmation can land after the second handle's view read the log and
/// before its sync loaded the cursors; the stall then lasts.
#[tokio::test(flavor = "multi_thread")]
async fn a_handle_opened_while_another_pushes_counts_the_confirmations() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    synced(&a).await;
    for _ in 0..20 {
        a.spaces().create().await.unwrap();
        let b = open_at(&dir, Some(&relay.url())).await;
        synced(&b).await;
    }
}

/// The first handle sees a new relay epoch and forgets its relay
/// positions, as `welcome` does (NOC-915): every change it had confirmed
/// counts as unconfirmed again, on the handle opened beside it too. A
/// change it confirms again in the new epoch counts as confirmed on both.
#[tokio::test(flavor = "multi_thread")]
async fn a_handle_counts_the_positions_another_handle_forgot_on_a_new_epoch() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let (a, space) = first_handle(&relay, &dir).await;
    let again = space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("confirmed again"))])?;
            Ok(())
        })
        .await
        .unwrap();
    synced(&a).await;
    relay.proxy.cut();
    offline(&a).await;
    let b = open_at(&dir, None).await;
    assert_eq!(
        b.sync().current().unconfirmed,
        0,
        "the second handle reads the log"
    );

    {
        let mut inner = a.lock();
        inner.view.forget_relay_positions().unwrap();
        inner.view.set_relay_epoch([0xe7; 16]).unwrap();
    }
    let forgotten = a.sync().current().unconfirmed;
    assert!(
        forgotten > 1,
        "the first handle forgot {forgotten} positions"
    );
    assert_eq!(
        b.sync().current().unconfirmed,
        forgotten,
        "the second handle counts the forgotten positions"
    );

    a.lock()
        .view
        .confirm(space.id().0, again.change.0, 1)
        .unwrap();
    assert_eq!(a.sync().current().unconfirmed, forgotten - 1);
    assert_eq!(
        b.sync().current().unconfirmed,
        forgotten - 1,
        "the second handle counts the confirmation of the new epoch"
    );
}
