//! Pairing the same member again (RFC 0010, "Adding a device or an agent
//! to an account": "Pairing the same member again"; RFC 0009, "Accounts
//! and devices"; NOC-907, NOC-908): when the answer of a pairing never
//! reached the new device, or a later space of the pairing failed, a
//! second pairing with the same invitation counts each space where the
//! member already is a member under this account's certificate as done,
//! adds it to the spaces it is still missing from, and returns a fresh
//! answer. A member that another account certified is still refused with
//! `AlreadyMember`.

use std::collections::BTreeSet;

use ncdb_core::ids::MemberId;

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::members::{AddMember, NoticeCode, Role};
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

/// The membership entries that granted `member` a role in `space`, as
/// `db` folded them.
fn grants(db: &Db, space: crate::id::SpaceId, member: MemberId) -> usize {
    let inner = crate::db::lock(&db.inner);
    inner.spaces[&space.0]
        .checks
        .resolved()
        .member(member)
        .map_or(0, |state| state.grants.len())
}

/// The spaces of `db` where it is an admin: its app spaces and its
/// account space, those a pairing adds a new device to.
fn administered(db: &Db) -> Vec<crate::id::SpaceId> {
    let inner = crate::db::lock(&db.inner);
    let me = inner.member.key().id();
    inner
        .spaces
        .iter()
        .filter(|(_, state)| state.checks.resolved().role(me).is_some())
        .map(|(space, _)| crate::id::SpaceId(*space))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_pairing_after_a_lost_answer_returns_a_fresh_answer_that_completes() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    let project = now(laptop.spaces().create()).unwrap();
    let notes = now(laptop.spaces().create()).unwrap();
    let phone = waiting(&relay.url()).await;
    let invitation = now(phone.invitation());

    // The first answer never reaches the phone.
    let first = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap();
    let mut added: Vec<_> = first.added.iter().map(|(space, _)| *space).collect();
    added.sort();
    let mut expected = vec![project.id(), notes.id()];
    expected.sort();
    assert_eq!(added, expected);

    let second = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap();
    assert!(
        second.added.is_empty(),
        "every space was done: {:?}",
        second.added
    );
    assert!(second.ask_admins.is_empty());
    assert_ne!(
        second.answer, first.answer,
        "the account key is sealed afresh"
    );
    let notices = now(phone.account().complete_pairing(&second.answer)).unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);

    // The phone is a member of each space once: one membership entry
    // each, the account space's too.
    let member = invitation.key.id();
    let spaces = administered(&laptop);
    assert_eq!(spaces.len(), 3, "two app spaces and the account space");
    for space in spaces {
        assert_eq!(grants(&laptop, space, member), 1, "{space:?}");
    }
    synced(&laptop).await;
    eventually("the phone reads both spaces", || {
        now(phone.spaces().get(project.id())).is_ok() && now(phone.spaces().get(notes.id())).is_ok()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_pairing_adds_the_space_a_first_one_failed_on() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    now(laptop.spaces().create()).unwrap();
    let phone = waiting(&relay.url()).await;
    let invitation = now(phone.invitation());
    // The account space is created by the first pairing; then the last of
    // the three spaces the pairing goes through is stopped, as when the
    // relay answered `not_member` for it, so its add fails.
    crate::account::create(&mut crate::db::lock(&laptop.inner)).unwrap();
    let spaces = administered(&laptop);
    assert_eq!(spaces.len(), 3);
    // The relay is cut off once it confirmed the spaces, so that no
    // `added` of it lifts the stop below while the test pairs.
    synced(&laptop).await;
    relay.proxy.cut();
    eventually("the laptop lost the relay", || {
        laptop.sync().current().connection != crate::sync::Connection::Connected
    })
    .await;
    let last = *spaces.last().unwrap();
    let stop = |stopped: bool| {
        let mut inner = crate::db::lock(&laptop.inner);
        let sync = inner.sync.as_mut().expect("the laptop syncs");
        match stopped {
            true => sync.stopped.insert(last.0),
            false => sync.stopped.remove(&last.0),
        };
    };
    stop(true);
    let refused = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotMember);
    // The pairing adds the app spaces first, the account space last
    // (NOC-979), so an app space before the stopped one took the member.
    let member = invitation.key.id();
    let account_space = crate::account::space(&crate::db::lock(&laptop.inner));
    let earlier = *spaces
        .iter()
        .find(|space| **space != last && Some(space.0) != account_space)
        .expect("an app space besides the stopped one");
    assert_eq!(grants(&laptop, earlier, member), 1);
    assert_eq!(grants(&laptop, last, member), 0);

    stop(false);
    let second = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap();
    let expected: Vec<_> = [last]
        .into_iter()
        .filter(|space| Some(space.0) != account_space)
        .collect();
    let added: Vec<_> = second.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, expected, "only the space this pairing added");
    for space in &spaces {
        assert_eq!(grants(&laptop, *space, member), 1, "{space:?}");
    }
    let notices = now(phone.account().complete_pairing(&second.answer)).unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_another_account_certified_is_still_refused_as_already_a_member() {
    let theirs_account = ed25519_dalek::SigningKey::from_bytes(&[0x33; 32]);
    let relay = LocalRelay::with(BTreeSet::from([
        account().verifying_key().to_bytes(),
        theirs_account.verifying_key().to_bytes(),
    ]))
    .await;
    let laptop = open(LAPTOP, &relay.url()).await;
    let project = now(laptop.spaces().create()).unwrap();
    // A device of another account, an admin of the laptop's space.
    let other = Db::open_as(
        OpenOptions::new(LOCK).in_memory().relay(&relay.url()),
        [OTHER; 32],
        [OTHER ^ 0x80; 32],
        theirs_account,
    )
    .await
    .unwrap();
    let options = AddMember {
        role: Role::Admin,
        fingerprint: Some(now(other.invitation()).fingerprint()),
    };
    now(project.members().add(&now(other.invitation()), options)).unwrap();
    synced(&laptop).await;
    eventually("the other device joined the space", || {
        now(other.spaces().get(project.id())).is_ok()
    })
    .await;

    // The other account pairs the phone first, into the laptop's space
    // too, and its answer is lost.
    let phone = waiting(&relay.url()).await;
    let invitation = now(phone.invitation());
    let theirs = now(other.account().pair(PairKind::Device, &invitation)).unwrap();
    assert!(theirs.added.iter().any(|(space, _)| *space == project.id()));
    synced(&other).await;
    let member = invitation.key.id();
    eventually("the laptop learns the phone's membership", || {
        grants(&laptop, project.id(), member) == 1
    })
    .await;

    let before: Vec<_> = administered(&laptop)
        .into_iter()
        .map(|space| grants(&laptop, space, member))
        .collect();
    let refused = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::AlreadyMember);
    let after: Vec<_> = administered(&laptop)
        .into_iter()
        .map(|space| grants(&laptop, space, member))
        .collect();
    assert_eq!(after, before, "the refusal adds the phone nowhere");
}
