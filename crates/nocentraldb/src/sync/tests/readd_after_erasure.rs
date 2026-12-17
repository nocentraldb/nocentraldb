//! Adding a removed member of a second account again after a provisional
//! erasure in between (NOC-960; RFC 0008, "Membership entry", "A
//! re-grant", and "A provisional erasure in a space with one account"):
//! once the helper is removed, the space has one account, whose own
//! sign-off makes the erasure provisional, and members keep the person key.
//! The re-add then rotates to a fresh generation, which leaves the erased
//! person's key out (Carsten, 2026-12-13, NOC-962; NOC-974), and the relay
//! accepts every change it writes. The helper reads what is written after
//! the re-add, but never holds the erased key nor reads the person.

use super::support::*;
use crate::Value;
use crate::db::{Db, OpenOptions, lock};
use crate::members::{AddMember, MemberId, NoticeCode, Role};
use crate::object::Object;
use crate::space::Space;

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
async fn anna(space: &Space) -> Object {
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

/// Whether `db` holds a person key of `space` that `performer` folds as
/// shredded.
fn holds_the_erased_key(db: &Db, performer: &Db, space: &Space) -> bool {
    let erased: Vec<[u8; 16]> = lock(&performer.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .person_keys()
        .filter(|(_, key)| key.shred.is_some())
        .map(|(id, _)| id)
        .collect();
    assert!(!erased.is_empty(), "the performer folds the shred");
    let inner = lock(&db.inner);
    inner
        .spaces
        .get(&space.id().0)
        .is_some_and(|state| erased.iter().any(|id| state.person_keys.contains_key(id)))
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
    let resolved = lock(&performer.inner).spaces[&space.id().0]
        .checks
        .resolved()
        .member(invitation.key.id())
        .map(|member| member.role);
    assert_eq!(resolved, Some(Some(Role::Writer.into())));

    // The helper reads what is written after the re-add, a person's name
    // included, whose key it fetches.
    let after = space
        .write(|tx| {
            tx.create("projects", [("name", Value::from("after the re-add"))])?;
            Ok(())
        })
        .await
        .unwrap()
        .ids[0];
    synced(&performer).await;
    let on_helper = helper.spaces().get(space.id()).await.unwrap();
    let mut name = None;
    for _ in 0..200 {
        let read = on_helper.get("projects", after).await.unwrap();
        name = read.and_then(|read| read.get::<&str>("name").unwrap().map(str::to_owned));
        if name.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(name.as_deref(), Some("after the re-add"));
    // But it never holds the erased key, and never reads the person.
    assert!(
        !holds_the_erased_key(&helper, &performer, &space),
        "the helper holds no key of the erased person"
    );
    let read = on_helper.get("projects", person.id()).await.unwrap();
    let read = read.expect("the helper holds the object");
    assert_eq!(read.get::<&str>("name").unwrap(), None);
    assert_eq!(read.erased(), ["name"]);
}
