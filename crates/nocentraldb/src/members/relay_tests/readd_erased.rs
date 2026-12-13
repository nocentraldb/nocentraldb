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
