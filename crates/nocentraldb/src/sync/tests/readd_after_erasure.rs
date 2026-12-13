//! Adding a removed member of a second account again after a provisional
//! erasure in between (NOC-960; RFC 0008, "Membership entry", "A
//! re-grant", and "A provisional erasure in a space with one account"):
//! once the helper is removed, the space has one account, whose own
//! sign-off makes the erasure provisional, and members keep the person key.
//! The re-add then rotates to a fresh generation, which re-wraps the person
//! key (RFC 0003, "Removing a member and rotating the space key", step 3),
//! and the relay accepts every change it writes.

use super::support::*;
use crate::Value;
use crate::db::{Db, OpenOptions};
use crate::members::{AddMember, MemberId, NoticeCode, Role};
use crate::object::Object;

/// The performer, of the simulated account.
const PERFORMER: Who = 1;
/// The helper, of a second account.
const HELPER: Who = 4;

/// The helper's database, of a second account, on the personal model.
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
fn writer(invitation: &crate::members::Invitation) -> AddMember {
    AddMember {
        role: Role::Writer,
        fingerprint: Some(invitation.fingerprint()),
    }
}

/// The person Anna, written into `space`, as `space` reads her.
async fn anna(space: &crate::space::Space) -> Object {
    let id = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    space.get("projects", id).await.unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_member_is_added_again_after_a_provisional_erasure() {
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
    let person = anna(&space).await;
    synced(&performer).await;
    space
        .members()
        .remove(MemberId(invitation.key.id()))
        .await
        .unwrap();
    synced(&performer).await;
    let request = performer.erasure_request(&person).await.unwrap();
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
    let resolved = crate::db::lock(&performer.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .member(invitation.key.id())
        .map(|member| member.role);
    assert_eq!(resolved, Some(Some(Role::Writer.into())));
}
