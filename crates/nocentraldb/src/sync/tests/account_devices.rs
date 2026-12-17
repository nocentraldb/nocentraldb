//! The account's devices follow each other into its spaces for the
//! account's whole life (RFC 0010, "Which spaces a new device
//! joins"; NOC-979): whenever a device of the account is an admin of a
//! space and another device of the account was never a member of it, the
//! admin device's SDK adds the other device, with the role the account's
//! devices hold there. A space created after pairing, one shared with a
//! device as an admin, and one that a pairing missed reach every device
//! of the account. Agents join nothing automatically, and a device that
//! left a space is not added again.

use ncdb_core::ids::MemberId;
use ncdb_core::membership::Role as CoreRole;

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::id::SpaceId;
use crate::members::{AddMember, Role};
use crate::pairing::PairKind;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;
/// A device of another account.
const OTHER: Who = 3;

/// A new database waiting to be paired, syncing with the relay at `url`.
async fn waiting(url: &str) -> Db {
    Db::open(OpenOptions::new(LOCK).in_memory().relay(url).pairing())
        .await
        .expect("the test lock opens")
}

/// A phone the laptop paired, once it holds the account space.
async fn paired_phone(laptop: &Db, url: &str) -> Db {
    let phone = waiting(url).await;
    let paired = now(laptop
        .account()
        .pair(PairKind::Device, &now(phone.invitation())))
    .unwrap();
    now(phone.account().complete_pairing(&paired.answer)).unwrap();
    synced(laptop).await;
    eventually("the phone holds the account space", || {
        crate::account::space(&crate::db::lock(&phone.inner)).is_some()
    })
    .await;
    phone
}

/// The member id of `db`.
fn id_of(db: &Db) -> MemberId {
    crate::db::lock(&db.inner).member.key().id()
}

/// The role of `member` in `space`, as `db` folded it.
fn role(db: &Db, space: SpaceId, member: MemberId) -> Option<CoreRole> {
    let inner = crate::db::lock(&db.inner);
    inner
        .spaces
        .get(&space.0)
        .and_then(|state| state.checks.resolved().role(member))
}

/// Whether `db` lists `space` in `spaces().list()` and opens it.
fn reads(db: &Db, space: SpaceId) -> bool {
    now(db.spaces().list()).is_ok_and(|list| list.iter().any(|info| info.id == space))
        && now(db.spaces().get(space)).is_ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_the_laptop_creates_after_pairing_reaches_the_phone() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;

    let later = now(laptop.spaces().create()).unwrap();
    assert_eq!(
        role(&laptop, later.id(), id_of(&phone)),
        Some(CoreRole::Admin),
        "the laptop adds the phone as it creates the space"
    );
    synced(&laptop).await;
    eventually("the phone reads the laptop's new space", || {
        reads(&phone, later.id())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_the_phone_creates_reaches_the_laptop() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;

    let phones = now(phone.spaces().create()).unwrap();
    synced(&phone).await;
    eventually("the laptop reads the phone's new space", || {
        reads(&laptop, phones.id())
    })
    .await;
    assert_eq!(
        role(&laptop, phones.id(), id_of(&laptop)),
        Some(CoreRole::Admin)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_shared_with_the_laptop_as_an_admin_reaches_the_phone() {
    let theirs_account = ed25519_dalek::SigningKey::from_bytes(&[0x33; 32]);
    let relay = LocalRelay::with(std::collections::BTreeSet::from([
        account().verifying_key().to_bytes(),
        theirs_account.verifying_key().to_bytes(),
    ]))
    .await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;
    let other = Db::open_as(
        OpenOptions::new(LOCK).in_memory().relay(&relay.url()),
        [OTHER; 32],
        [OTHER ^ 0x80; 32],
        theirs_account,
    )
    .await
    .unwrap();
    let theirs = now(other.spaces().create()).unwrap();
    let invitation = now(laptop.invitation());
    let options = AddMember {
        role: Role::Admin,
        fingerprint: Some(invitation.fingerprint()),
    };
    now(theirs.members().add(&invitation, options)).unwrap();
    synced(&other).await;

    eventually("the phone reads the space shared with the laptop", || {
        reads(&phone, theirs.id())
    })
    .await;
    assert_eq!(
        role(&phone, theirs.id(), id_of(&phone)),
        Some(CoreRole::Admin)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_shared_with_the_laptop_as_a_writer_does_not_reach_the_phone() {
    let theirs_account = ed25519_dalek::SigningKey::from_bytes(&[0x33; 32]);
    let relay = LocalRelay::with(std::collections::BTreeSet::from([
        account().verifying_key().to_bytes(),
        theirs_account.verifying_key().to_bytes(),
    ]))
    .await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;
    let other = Db::open_as(
        OpenOptions::new(LOCK).in_memory().relay(&relay.url()),
        [OTHER; 32],
        [OTHER ^ 0x80; 32],
        theirs_account,
    )
    .await
    .unwrap();
    let theirs = now(other.spaces().create()).unwrap();
    let invitation = now(laptop.invitation());
    let options = AddMember {
        role: Role::Writer,
        fingerprint: Some(invitation.fingerprint()),
    };
    now(theirs.members().add(&invitation, options)).unwrap();
    synced(&other).await;
    eventually("the laptop joined their space", || {
        reads(&laptop, theirs.id())
    })
    .await;
    // A later space of the laptop's carries its fold to the phone, so that
    // the phone would have seen an add the laptop wrote with it.
    let later = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    eventually("the phone reads the laptop's later space", || {
        reads(&phone, later.id())
    })
    .await;

    assert_eq!(role(&laptop, theirs.id(), id_of(&phone)), None);
    assert!(now(phone.spaces().get(theirs.id())).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_space_another_device_administers_reaches_a_device_it_did_not_pair() {
    // The pairing misses the phone's space, which the laptop does not
    // hold: the phone adds the tablet once the tablet's certificate
    // reaches it in the account space.
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;
    let phones = now(phone.spaces().create()).unwrap();
    // The laptop leaves the phone's space, so it does not administer it.
    synced(&phone).await;
    eventually("the laptop reads the phone's space", || {
        reads(&laptop, phones.id())
    })
    .await;
    now(now(laptop.spaces().get(phones.id())).unwrap().leave()).unwrap();
    synced(&laptop).await;

    let tablet = paired_phone(&laptop, &relay.url()).await;
    eventually("the tablet reads the phone's space", || {
        reads(&tablet, phones.id())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_joins_no_space_the_laptop_creates_later() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let agent = Db::open(
        OpenOptions::new(LOCK)
            .in_memory()
            .relay(&relay.url())
            .pairing()
            .agent(),
    )
    .await
    .unwrap();
    let paired = now(laptop
        .account()
        .pair(PairKind::Agent, &now(agent.invitation())))
    .unwrap();
    now(agent.account().complete_pairing(&paired.answer)).unwrap();
    synced(&laptop).await;

    let later = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    assert_eq!(role(&laptop, later.id(), id_of(&agent)), None);
    assert!(now(agent.spaces().list()).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_left_a_space_is_not_added_again() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;
    let later = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    eventually("the phone reads the laptop's new space", || {
        reads(&phone, later.id())
    })
    .await;

    now(now(phone.spaces().get(later.id())).unwrap().leave()).unwrap();
    synced(&phone).await;
    eventually("the laptop sees the phone leave", || {
        role(&laptop, later.id(), id_of(&phone)).is_none()
    })
    .await;
    // Another space of the laptop's makes it reconcile again.
    let again = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    assert_eq!(
        role(&laptop, again.id(), id_of(&phone)),
        Some(CoreRole::Admin)
    );
    assert_eq!(role(&laptop, later.id(), id_of(&phone)), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_an_admin_removed_from_a_space_is_not_added_again() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;
    let later = now(laptop.spaces().create()).unwrap();
    assert_eq!(
        role(&laptop, later.id(), id_of(&phone)),
        Some(CoreRole::Admin)
    );

    now(later
        .members()
        .remove(crate::members::MemberId(id_of(&phone))))
    .unwrap();
    // Another space of the laptop's makes it reconcile again.
    let again = now(laptop.spaces().create()).unwrap();
    assert_eq!(
        role(&laptop, again.id(), id_of(&phone)),
        Some(CoreRole::Admin)
    );
    assert_eq!(role(&laptop, later.id(), id_of(&phone)), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_the_account_marks_lost_is_not_added() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let phone = paired_phone(&laptop, &relay.url()).await;
    // The phone's record says `removed` in the account space, as another
    // device of the account marks a lost one, while the phone is still a
    // member of the account space.
    phone.mark_self_removed().unwrap();
    synced(&phone).await;
    let lost = id_of(&phone).0;
    eventually("the laptop reads that the phone is lost", || {
        crate::account::members(&crate::db::lock(&laptop.inner))
            .unwrap()
            .iter()
            .any(|record| record.member == lost && record.removed)
    })
    .await;

    let later = now(laptop.spaces().create()).unwrap();
    assert_eq!(role(&laptop, later.id(), id_of(&phone)), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_lost_device_renewed_the_account_key_a_new_space_reaches_a_remaining_device() {
    use super::remove_member::{devices, held, member, words};
    let relay = LocalRelay::start().await;
    // The tablet joined the account space under the old account key.
    let (laptop, phone, tablet, _shared) = devices(&relay).await;
    now(laptop.account().remove_member(member(&phone), &words())).unwrap();
    let renewed = held(&laptop);
    synced(&laptop).await;
    eventually("the tablet holds the new account key", || {
        held(&tablet) == renewed
    })
    .await;

    let later = now(laptop.spaces().create()).unwrap();
    assert_eq!(
        role(&laptop, later.id(), id_of(&tablet)),
        Some(CoreRole::Admin),
        "the laptop adds the tablet under the new account key"
    );
    let certified = crate::db::lock(&laptop.inner).spaces[&later.id().0]
        .checks
        .resolved()
        .member(id_of(&tablet))
        .expect("the tablet is a member")
        .certificate
        .account_key;
    assert_eq!(
        certified, renewed.1,
        "certified afresh under the renewed key"
    );
    assert_eq!(role(&laptop, later.id(), id_of(&phone)), None);
    synced(&laptop).await;
    eventually("the tablet reads the new space", || {
        reads(&tablet, later.id())
    })
    .await;
}
