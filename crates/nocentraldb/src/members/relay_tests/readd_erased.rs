//! Adding a removed member of a second account again while an erasure is
//! provisional (NOC-960; RFC 0008, "Membership entry", "A re-grant", and
//! "A provisional erasure in a space with one account"; Carsten,
//! 2026-12-13, NOC-962): once the helper is removed, the space has one
//! account, whose own sign-off makes the erasure provisional. The re-add
//! rotates to a fresh generation without re-wrapping the provisionally
//! shredded person key, and the relay accepts every change it writes.

use crate::db::{Db, OpenOptions, lock};
use crate::members::{AddMember, Invitation, MemberId, NoticeCode, Role};
use crate::sync::tests::support::*;
use crate::value::Value;

/// The performer, of the simulated account.
const PERFORMER: Who = 1;
/// The helper, of a second account.
const HELPER: Who = 4;

/// The helper's database, of a second account.
async fn helper(url: &str) -> Db {
    let options = OpenOptions::new(&crate::personal_write_tests::lock())
        .in_memory()
        .relay(url);
    Db::open_as(
        options,
        [HELPER; 32],
        [HELPER ^ 0x80; 32],
        space::other_account(1),
    )
    .await
    .expect("the personal lock opens")
}

/// A writer, its account confirmed by `invitation`'s fingerprint.
fn writer(invitation: &Invitation) -> AddMember {
    AddMember {
        role: Role::Writer,
        fingerprint: Some(invitation.fingerprint()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_member_is_added_again_while_an_erasure_is_provisional() {
    let relay = LocalRelay::start().await;
    let lock_json = crate::personal_write_tests::lock();
    let performer = open_with(PERFORMER, &relay.url(), &lock_json).await;
    let helper = helper(&relay.url()).await;
    let invitation = helper.invitation().await;
    let space = performer.spaces().create().await.unwrap();
    space
        .members()
        .add(&invitation, writer(&invitation))
        .await
        .unwrap();
    let id = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    let anna = space.get("projects", id).await.unwrap().unwrap();
    synced(&performer).await;
    space
        .members()
        .remove(MemberId(invitation.key.id()))
        .await
        .unwrap();
    synced(&performer).await;
    let request = performer.erasure_request(&anna).await.unwrap();
    let signed = performer.account().sign_off(&request).await.unwrap();
    let erased = performer.erase(&request, &signed.sign_offs).await.unwrap();
    assert!(erased.shreds[0].provisional, "the space has one account");
    synced(&performer).await;

    let notice = space
        .members()
        .add(&invitation, writer(&invitation))
        .await
        .unwrap();

    assert_eq!(notice.code, NoticeCode::MemberAdded);
    let status = synced(&performer).await;
    assert_eq!(status.refused, 0, "{:?}", space.status().current());
    let inner = lock(&performer.inner);
    let resolved = inner.spaces[&space.id().0].checks.resolved();
    let role = resolved
        .member(invitation.key.id())
        .and_then(|member| member.role);
    assert_eq!(role, Some(Role::Writer.into()));
    let fresh = resolved.current_generation().unwrap();
    let records: Vec<u64> = resolved
        .person_keys()
        .filter(|(_, key)| key.shred.is_some())
        .flat_map(|(_, key)| key.records.iter().map(|(g, _)| *g))
        .collect();
    assert!(!records.contains(&fresh), "no re-wrap of the shredded key");
}

/// Whether `db` holds a person key of `space` that `performer` folds as
/// shredded.
fn holds_the_erased_key(db: &Db, performer: &Db, space: &crate::space::Space) -> bool {
    let erased: Vec<[u8; 16]> = lock(&performer.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .person_keys()
        .filter(|(_, key)| key.shred.is_some())
        .map(|(id, _)| id)
        .collect();
    let inner = lock(&db.inner);
    inner
        .spaces
        .get(&space.id().0)
        .is_some_and(|state| erased.iter().any(|id| state.person_keys.contains_key(id)))
}

/// A space of one account where the helper was a writer and is added back
/// during a provisional erasure of Anna, who was written after the helper's
/// removal, so the helper never held her key; the helper holds the fresh
/// generation. Returns the performer, the helper, the space and the shred.
async fn added_back(relay: &LocalRelay) -> (Db, Db, crate::space::Space, crate::ChangeId) {
    let lock_json = crate::personal_write_tests::lock();
    let performer = open_with(PERFORMER, &relay.url(), &lock_json).await;
    let helper = helper(&relay.url()).await;
    let invitation = helper.invitation().await;
    let space = performer.spaces().create().await.unwrap();
    space
        .members()
        .add(&invitation, writer(&invitation))
        .await
        .unwrap();
    synced(&performer).await;
    space
        .members()
        .remove(MemberId(invitation.key.id()))
        .await
        .unwrap();
    let id = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    let anna = space.get("projects", id).await.unwrap().unwrap();
    synced(&performer).await;
    let request = performer.erasure_request(&anna).await.unwrap();
    let signed = performer.account().sign_off(&request).await.unwrap();
    let erased = performer.erase(&request, &signed.sign_offs).await.unwrap();
    assert!(erased.shreds[0].provisional, "the space has one account");
    synced(&performer).await;
    space
        .members()
        .add(&invitation, writer(&invitation))
        .await
        .unwrap();
    synced(&performer).await;
    let fresh = lock(&performer.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .current_generation()
        .unwrap();
    eventually("the helper holds the fresh generation", || {
        lock(&helper.inner)
            .spaces
            .get(&space.id().0)
            .is_some_and(|state| state.checks.space_key(fresh).is_some())
    })
    .await;
    (performer, helper, space, erased.shreds[0].shred)
}

/// A member added back during the 7 days is served no record of the erased
/// person's key, so it never holds it; after a take-back the person is no
/// longer erased, and it fetches the key like any other (NOC-962).
#[tokio::test(flavor = "multi_thread")]
async fn a_member_added_back_during_the_7_days_gets_the_erased_key_only_after_a_take_back() {
    let relay = LocalRelay::start().await;
    let (performer, helper, space, shred) = added_back(&relay).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(
        !holds_the_erased_key(&helper, &performer, &space),
        "the helper never holds the erased key during the 7 days"
    );
    let on_helper = helper.spaces().get(space.id()).await.unwrap();
    assert_eq!(
        on_helper.status().current().missing_person_keys,
        0,
        "an erased key is not missing"
    );

    space.erasures().take_back(shred).await.unwrap();
    synced(&performer).await;

    eventually("the helper fetches the key after the take-back", || {
        holds_the_erased_key(&helper, &performer, &space)
    })
    .await;
}

/// A relay that still served the record of an erased key, such as one that
/// was not upgraded, changes nothing: a member that does not hold the key
/// takes no fetched record of it (NOC-962).
#[tokio::test(flavor = "multi_thread")]
async fn a_fetched_record_of_an_erased_key_is_not_taken() {
    let relay = LocalRelay::start().await;
    let (performer, helper, space, _) = added_back(&relay).await;
    let served = relay.person_keys(space.id().0).await;
    let record = served
        .iter()
        .find(|record| {
            lock(&performer.inner).spaces[&space.id().0]
                .checks
                .resolved()
                .person_key(record.id.0)
                .is_some_and(|key| key.erased())
        })
        .expect("the relay keeps the erased key's record");
    let record = crate::sync::Record {
        person_key: record.id.0,
        generation: record.generation,
        writer: record.writer.0,
        wrapped: record.wrapped.clone(),
        signature: record.signature.as_slice().try_into().unwrap(),
    };

    let outcome = {
        let mut inner = lock(&helper.inner);
        let crate::db::Inner { view, spaces, .. } = &mut *inner;
        let state = spaces.get_mut(&space.id().0).unwrap();
        crate::sync::person_keys::fetched(view, state, space.id().0, &record).unwrap()
    };

    assert_eq!(outcome, crate::sync::person_keys::Outcome::Ignored);
    assert!(!holds_the_erased_key(&helper, &performer, &space));
}
