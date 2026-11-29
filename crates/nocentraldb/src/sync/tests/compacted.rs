//! A relay that answers `pull` or `subscribe` of a space with `compacted`
//! (RFC 0007, "The errors"; RFC 0009, "Sync and status"; NOC-630). A
//! launch client cannot fetch the archive, so the database stops syncing
//! only that space: the sync status reports `compacted`, nothing the pull
//! would bring is folded and its cursor stays, every other space keeps
//! syncing, and the database does not ask for the space again while it
//! stays open.

use std::time::Duration;

use ncdb_core::field_op;
use ncdb_core::ids::ObjectId as CoreObjectId;
use ncdb_core::membership::Role;

use super::compacting::CompactingRelay;
use super::support::*;
use crate::db::{Db, lock};
use crate::id::ObjectId;
use crate::value::Value;

/// The simulated admin who creates both spaces.
const ADMIN: Who = 0;
/// The member whose database syncs.
const ME: Who = 1;

const FIRST: CoreObjectId = CoreObjectId([0x11; 16]);
const LATER: CoreObjectId = CoreObjectId([0x22; 16]);

/// How long a test waits after the first `compacted` answer: longer than
/// several reconnects at the first backoffs take (`run::FIRST`, doubled
/// each time).
const SETTLE: Duration = Duration::from_millis(1500);

/// A space of `ADMIN`'s on the relay, with `ME` as a writer that holds the
/// space key, and one task.
async fn shared(relay: &LocalRelay, nonce: u8) -> (space::Space, Client) {
    let mut space = space::Space::with_model(ADMIN, [nonce; 16], super::rotation::model_id());
    let genesis = space.genesis.clone();
    let add = space.add(ADMIN, ME, Role::Writer, &[&genesis]);
    let own = space.envelope(ADMIN, ADMIN, &[&add]);
    let envelope = space.envelope(ADMIN, ME, &[&own]);
    let task = space.sealed(ADMIN, vec![field_op::create(FIRST, "tasks")]);
    let mut client = relay.client(ADMIN).await;
    push(&mut client, &[&genesis, &add, &own, &envelope, &task]).await;
    (space, client)
}

/// Whether the database holds the task `object` of `space`.
fn holds(db: &Db, space: &space::Space, object: CoreObjectId) -> bool {
    let handle = handle(db, space.space);
    matches!(now(handle.get("tasks", ObjectId(object))), Ok(Some(_)))
}

/// Two spaces on the relay, `compacted` and `fine`, and a database that
/// syncs through a proxy that answers `compacted` for the first. Both
/// orders of the spaces are covered: the space ids decide which one the
/// database syncs first.
struct Setup {
    relay: LocalRelay,
    proxy: CompactingRelay,
    compacted: space::Space,
    fine: space::Space,
    client: Client,
    db: Db,
}

async fn setup(compacted_nonce: u8, fine_nonce: u8) -> Setup {
    let relay = LocalRelay::start().await;
    let (compacted, _) = shared(&relay, compacted_nonce).await;
    let (fine, client) = shared(&relay, fine_nonce).await;
    let proxy = CompactingRelay::start(relay.url(), compacted.space).await;
    let db = open(ME, &proxy.url()).await;
    Setup {
        relay,
        proxy,
        compacted,
        fine,
        client,
        db,
    }
}

/// Both orders: the compacted space's id below, then above, the other's.
async fn both_orders() -> [Setup; 2] {
    let mut setups = Vec::new();
    for (compacted, fine) in [(7, 8), (8, 7)] {
        let setup = setup(compacted, fine).await;
        assert_eq!(
            setup.compacted.space < setup.fine.space,
            compacted == 7,
            "the nonces order the space ids"
        );
        setups.push(setup);
    }
    setups.try_into().ok().expect("two setups")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sync_status_reports_compacted() {
    for setup in both_orders().await {
        let db = &setup.db;
        eventually("the sync status reports compacted", || {
            db.sync().current().error.as_deref() == Some("compacted")
        })
        .await;
        // It stays while the connection serves the other space.
        eventually("the other space is synced", || {
            holds(db, &setup.fine, FIRST)
        })
        .await;
        assert_eq!(db.sync().current().error.as_deref(), Some("compacted"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_sealed_change_of_the_compacted_space_is_folded_and_its_cursor_stays() {
    for setup in both_orders().await {
        let db = &setup.db;
        eventually("the database asks for the compacted space", || {
            setup.proxy.asked() >= 1
        })
        .await;
        tokio::time::sleep(SETTLE).await;
        assert!(!holds(db, &setup.compacted, FIRST));
        // The space's control changes may come through `keys`, which a
        // joining member reads before its first pull and the relay does
        // not answer with `compacted` (RFC 0007, "Keys and the person-key
        // store"; NOC-658). The task, the one sealed change, comes only
        // through the pull: the last position of the relay's log.
        let space = setup.compacted.space;
        let task = *setup.relay.log(space).await.last().expect("a log");
        let inner = lock(&db.inner);
        assert_eq!(inner.view.relay_position(space, task), None);
        assert_eq!(crate::sync::apply::cursor(&inner, space), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_other_space_pulls_pushes_and_follows_live_entries() {
    for mut setup in both_orders().await {
        let db = &setup.db;
        eventually("the other space is pulled", || {
            holds(db, &setup.fine, FIRST)
        })
        .await;

        // A live entry through the subscription.
        let later = setup
            .fine
            .sealed(ADMIN, vec![field_op::create(LATER, "tasks")]);
        push(&mut setup.client, &[&later]).await;
        eventually("the live entry", || holds(db, &setup.fine, LATER)).await;

        // A write of this member is pushed and confirmed.
        let written = now(handle(db, setup.fine.space).write(|tx| {
            tx.create("tasks", [("title", Value::from("mine"))])?;
            Ok(())
        }))
        .expect("the write");
        eventually("the relay holds the write", || {
            let inner = lock(&db.inner);
            inner
                .view
                .relay_position(setup.fine.space, written.change.0)
                .is_some()
        })
        .await;
        let log = setup.relay.log(setup.fine.space).await;
        assert!(log.contains(&written.change.0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_database_does_not_ask_for_the_compacted_space_again() {
    for setup in both_orders().await {
        eventually("the database asks for the compacted space", || {
            setup.proxy.asked() >= 1
        })
        .await;
        tokio::time::sleep(SETTLE).await;
        assert_eq!(setup.proxy.asked(), 1, "asks for the compacted space");
        assert_eq!(setup.proxy.connections(), 1, "connections");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscribe_answered_with_compacted_stops_only_that_space_too() {
    let relay = LocalRelay::start().await;
    let (compacted, _) = shared(&relay, 7).await;
    let (mut fine, mut client) = shared(&relay, 8).await;
    let proxy = CompactingRelay::answering(relay.url(), compacted.space, &["subscribe"]).await;
    let db = open(ME, &proxy.url()).await;

    eventually("the sync status reports compacted", || {
        db.sync().current().error.as_deref() == Some("compacted")
    })
    .await;
    // What the pull before the subscribe folded stays.
    assert!(holds(&db, &compacted, FIRST));
    let later = fine.sealed(ADMIN, vec![field_op::create(LATER, "tasks")]);
    push(&mut client, &[&later]).await;
    eventually("the live entry of the other space", || {
        holds(&db, &fine, LATER)
    })
    .await;
    tokio::time::sleep(SETTLE).await;
    assert_eq!(proxy.asked(), 1, "subscribes to the compacted space");
    assert_eq!(proxy.connections(), 1, "connections");
    assert_eq!(db.sync().current().error.as_deref(), Some("compacted"));
}
