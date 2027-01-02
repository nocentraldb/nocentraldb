//! Two handles on one database file that both write (NOC-1080): each
//! takes the member's next sequence, heads, clock and key from what the
//! other committed, so no two changes of the member share a sequence,
//! whether a handle syncs, receives another member's changes, adds or
//! removes a member, or only writes.

use super::beside::{open_at, write};
use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::members::{AddMember, Role};
use crate::space::Space;
use crate::sync::Connection;
use crate::value::Value;

/// A member of an account of its own, in memory, syncing with `relay`.
async fn other_member(relay: &LocalRelay) -> Db {
    Db::open(OpenOptions::new(LOCK).in_memory().relay(&relay.url()))
        .await
        .expect("the test lock opens")
}

/// Adds `joining` to `space` as a writer, and waits until it holds it.
pub(super) async fn add(space: &Space, joining: &Db) -> Space {
    let invitation = joining.invitation().await;
    let options = AddMember {
        role: Role::Writer,
        fingerprint: Some(invitation.fingerprint()),
    };
    space.members().add(&invitation, options).await.unwrap();
    let mut joined = None;
    eventually("the other member holds the space", || {
        joined = now(joining.spaces().get(space.id())).ok();
        joined.is_some()
    })
    .await;
    joined.unwrap()
}

/// The equivocations `db` reports in `space`.
fn equivocations(db: &Db, space: &Space) -> usize {
    handle(db, space.id().0)
        .status()
        .current()
        .equivocations
        .len()
}

/// How many of the tasks `ids` `space` reads.
async fn read(space: &Space, ids: &[crate::ObjectId]) -> usize {
    let mut found = 0;
    for id in ids {
        if space.get("tasks", *id).await.unwrap().is_some() {
            found += 1;
        }
    }
    found
}

async fn create(space: &Space, title: &str) -> crate::ObjectId {
    space
        .write(|tx| {
            tx.create("tasks", [("title", Value::from(title))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_syncing_handle_pushes_what_a_handle_beside_it_wrote_under_new_sequences() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    let other = other_member(&relay).await;
    let theirs = add(&space, &other).await;
    synced(&a).await;

    let b = open_at(&dir, None).await;
    let in_b = handle(&b, space.id().0);
    let mut ids = Vec::new();
    for title in ["b1", "b2", "b3"] {
        ids.push(create(&in_b, title).await);
    }
    ids.push(create(&space, "a1").await);
    ids.push(create(&in_b, "b4").await);
    ids.push(create(&space, "a2").await);
    eventually("the syncing handle pushed every change", || {
        a.sync().current().unconfirmed == 0
    })
    .await;
    let count = ids.len();
    eventually("the other member reads every change", || {
        now(read(&theirs, &ids)) == count
    })
    .await;

    assert_eq!(equivocations(&a, &space), 0);
    assert_eq!(equivocations(&other, &space), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_syncing_handles_receive_one_change_and_write_after_it() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    let other = other_member(&relay).await;
    let theirs = add(&space, &other).await;
    synced(&a).await;
    let b = open_at(&dir, Some(&relay.url())).await;
    synced(&b).await;
    let in_b = handle(&b, space.id().0);

    for round in 0..3 {
        let received = create(&theirs, &format!("theirs {round}")).await;
        synced(&other).await;
        eventually("both handles read the other member's change", || {
            now(space.get("tasks", received)).unwrap().is_some()
                && now(in_b.get("tasks", received)).unwrap().is_some()
        })
        .await;
        let mine = [
            create(&in_b, &format!("b {round}")).await,
            create(&space, &format!("a {round}")).await,
        ];
        synced(&a).await;
        synced(&b).await;
        eventually("the other member reads both handles' changes", || {
            now(read(&theirs, &mine)) == 2
        })
        .await;
    }

    for db in [&a, &b] {
        let status = db.sync().current();
        assert_eq!(status.connection, Connection::Connected, "{status:?}");
        assert_eq!(status.refused, 0);
    }
    assert_eq!(equivocations(&a, &space), 0);
    assert_eq!(equivocations(&b, &space), 0);
    assert_eq!(equivocations(&other, &space), 0);
}

/// A handle adds a member (`members/batch.rs`) after the handle beside it
/// wrote: the control change takes the next sequence too.
#[tokio::test(flavor = "multi_thread")]
async fn a_member_added_after_the_other_handle_wrote_takes_the_next_sequence() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    write(&space, "a1").await;
    synced(&a).await;

    let b = open_at(&dir, None).await;
    write(&handle(&b, space.id().0), "b1").await;
    let other = other_member(&relay).await;
    add(&space, &other).await;
    synced(&a).await;

    assert_eq!(equivocations(&a, &space), 0);
    eventually("the other member holds every change", || {
        equivocations(&other, &space) == 0 && other.sync().current().unconfirmed == 0
    })
    .await;
    assert_eq!(equivocations(&other, &space), 0);
}

/// One handle removes a member, which rotates the space's key; the handle
/// beside it, opened before, then writes under the new generation, and
/// the removed member does not read it.
#[tokio::test(flavor = "multi_thread")]
async fn after_the_other_handle_removed_a_member_a_write_seals_under_the_new_key() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    let other = other_member(&relay).await;
    add(&space, &other).await;
    synced(&a).await;
    let b = open_at(&dir, None).await;
    let in_b = handle(&b, space.id().0);
    let before = generation(&b, &space);

    space.members().remove(other.member()).await.unwrap();
    let after = generation(&a, &space);
    assert_ne!(before, after, "the removal rotates the key");
    let written = create(&in_b, "after the removal").await;

    assert_eq!(sealed_under(&b, &space), after);
    let _ = written;
    assert_eq!(equivocations(&a, &space), 0);
    assert_eq!(equivocations(&b, &space), 0);
}

/// The current generation of `space` as `db`'s state holds it.
fn generation(db: &Db, space: &Space) -> Option<u64> {
    db.lock().spaces[&space.id().0]
        .checks
        .resolved()
        .current_generation()
}

/// The generation `db`'s last change in `space` was sealed under, as its
/// log holds it.
fn sealed_under(db: &Db, space: &Space) -> Option<u64> {
    let inner = db.lock();
    let log = inner.view.log(space.id().0).expect("the space's log");
    let last = log.ids().last().expect("a change");
    log.fields(last).map(|fields| fields.key_generation)
}

/// Another handle rotates the key exactly after a handle took the state
/// for a write and before the write takes the write lock (NOC-1080): the
/// write reads the rotation once it holds the lock, and seals under the
/// new key with the next sequence.
#[tokio::test(flavor = "multi_thread")]
async fn a_rotation_committed_just_before_a_write_takes_the_lock_is_what_it_seals_under() {
    let relay = LocalRelay::start().await;
    let dir = TempDir::new();
    let a = open_at(&dir, Some(&relay.url())).await;
    let space = a.spaces().create().await.unwrap();
    let other = other_member(&relay).await;
    add(&space, &other).await;
    synced(&a).await;
    let b = open_at(&dir, None).await;
    let in_b = handle(&b, space.id().0);
    let before = generation(&b, &space);

    let (removes, removed) = (space.clone(), other.member());
    crate::elsewhere::hook::before_lock(move || {
        now(removes.members().remove(removed)).unwrap();
    });
    create(&in_b, "after the removal").await;

    let after = generation(&a, &space);
    assert_ne!(before, after, "the removal rotated the key");
    assert_eq!(generation(&b, &space), after);
    assert_eq!(sealed_under(&b, &space), after);
    assert_eq!(equivocations(&a, &space), 0);
    assert_eq!(equivocations(&b, &space), 0);
}

/// The SDK's own write at open, here the device's records in the account
/// space, reads what another handle committed just before it takes the
/// write lock (NOC-1080): the other handle wrote the same records, so the
/// opening handle finds them current and writes nothing under a sequence
/// that handle took.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_at_open_reads_what_another_handle_committed_just_before_it() {
    let dir = std::sync::Arc::new(TempDir::new());
    let a = open_at(&dir, None).await;
    a.spaces().create().await.unwrap();
    // A space the account's records do not list yet: the next open
    // writes its membership record.
    let model = a.lock().model_id;
    crate::space::create_space(&mut a.lock(), model).unwrap();
    let account = crate::account::space(&a.lock()).expect("the account space");
    let held = a.lock().view.log(account).unwrap().len();

    let records = dir.clone();
    crate::elsewhere::hook::before_lock(move || {
        // A third handle opens and writes the records first.
        drop(now(open_at(&records, None)));
    });
    let b = open_at(&dir, None).await;

    assert_eq!(
        b.lock().view.log(account).unwrap().len(),
        held + 1,
        "one handle wrote the record"
    );
    let account = handle(&b, account);
    assert!(account.status().current().equivocations.is_empty());
    assert!(
        handle(&a, account.id().0)
            .status()
            .current()
            .equivocations
            .is_empty()
    );
}

/// A write whose commit fails takes back the person key it drew: neither
/// the space's state, nor the keys the view opens with, nor the records
/// syncing puts hold it; the next write draws a key of its own, which
/// opens its field and reaches the relay (NOC-1080).
#[tokio::test(flavor = "multi_thread")]
async fn a_write_whose_commit_fails_leaves_no_person_key_behind() {
    let relay = LocalRelay::start().await;
    let lock_json = crate::personal_write_tests::lock();
    let db = super::support::open_with(1, &relay.url(), &lock_json).await;
    let project = db.spaces().create().await.unwrap();
    let id = project.id().0;
    synced(&db).await;

    crate::elsewhere::hook::fail_next_commit();
    let failed = project
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna"))])?;
            Ok(())
        })
        .await;
    assert!(failed.is_err());
    {
        let inner = db.lock();
        let state = &inner.spaces[&id];
        assert!(state.person_keys.is_empty(), "the space holds no key");
        assert!(state.opened.is_empty());
        assert!(
            inner.view.person_keys_opened(id).is_empty(),
            "the view opens with no key"
        );
        let puts = inner.sync.as_ref().and_then(|sync| sync.puts.get(&id));
        assert!(puts.is_none_or(Vec::is_empty), "syncing puts no record");
        assert!(inner.view.person_key_records(id).unwrap().is_empty());
    }

    let written = project
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Ben"))])?;
            Ok(())
        })
        .await
        .unwrap();
    let object = project
        .get("projects", written.ids[0])
        .await
        .unwrap()
        .unwrap();
    assert_eq!(object.get::<&str>("name").unwrap(), Some("Ben"));
    assert_eq!(db.lock().spaces[&id].person_keys.len(), 1);
    eventually("the record reaches the relay", || {
        db.lock()
            .view
            .waiting_person_key_records()
            .unwrap()
            .is_empty()
    })
    .await;
}
