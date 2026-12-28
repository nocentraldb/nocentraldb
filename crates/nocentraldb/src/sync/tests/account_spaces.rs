//! `db.account().spaces()` (RFC 0010, "The account space"; NOC-1048): a
//! new device of the account lists the account's app spaces as the
//! account space records them, each `held` once the device holds it, and
//! `caught_up` once the account space caught up with the relay.

use std::time::Duration;

use futures_core::Stream;

use super::support::*;
use crate::account::{AccountSpace, AccountSpaceList};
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

/// Pairs `phone` as a device of the laptop's account.
async fn pair(laptop: &Db, phone: &Db) {
    let paired = now(laptop
        .account()
        .pair(PairKind::Device, &now(phone.invitation())))
    .unwrap();
    now(phone.account().complete_pairing(&paired.answer)).unwrap();
    synced(laptop).await;
}

/// The list `db` gives now.
fn listed(db: &Db) -> AccountSpaceList {
    db.account().spaces().current().unwrap()
}

/// The spaces of `list`, each with whether it is held.
fn spaces(list: &AccountSpaceList) -> Vec<(SpaceId, bool)> {
    list.spaces
        .iter()
        .map(|AccountSpace { id, held, .. }| (*id, *held))
        .collect()
}

/// `ids` in the order the list gives them, each with `held`.
fn sorted(mut ids: Vec<SpaceId>, held: bool) -> Vec<(SpaceId, bool)> {
    ids.sort();
    ids.into_iter().map(|id| (id, held)).collect()
}

/// The next list `stream` yields, within a few seconds.
async fn next(stream: &mut (impl Stream<Item = AccountSpaceList> + Unpin)) -> AccountSpaceList {
    let item = std::future::poll_fn(|cx| std::pin::Pin::new(&mut *stream).poll_next(cx));
    tokio::time::timeout(Duration::from_secs(20), item)
        .await
        .expect("a list in time")
        .expect("the stream does not end")
}

/// The lists `stream` yields until one satisfies `done`, that one last.
async fn until(
    stream: &mut (impl Stream<Item = AccountSpaceList> + Unpin),
    done: impl Fn(&AccountSpaceList) -> bool,
) -> Vec<AccountSpaceList> {
    let mut seen = Vec::new();
    loop {
        let list = next(stream).await;
        let last = done(&list);
        seen.push(list);
        if last {
            return seen;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_device_lists_the_accounts_two_spaces() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    let first = now(laptop.spaces().create()).unwrap();
    let second = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    let phone = waiting(&relay.url()).await;
    assert_eq!(spaces(&listed(&phone)), Vec::new());

    pair(&laptop, &phone).await;

    let both = sorted(vec![first.id(), second.id()], true);
    eventually("the phone lists both spaces, held", || {
        let list = listed(&phone);
        spaces(&list) == both && list.caught_up
    })
    .await;
    assert_eq!(spaces(&listed(&laptop)), both);
}

#[tokio::test(flavor = "multi_thread")]
async fn held_turns_true_as_each_space_arrives() {
    // The laptop writes in two spaces of another account, so the pairing
    // adds the phone to neither: each arrives once their admin adds it.
    let theirs_account = ed25519_dalek::SigningKey::from_bytes(&[0x33; 32]);
    let relay = LocalRelay::with(std::collections::BTreeSet::from([
        account().verifying_key().to_bytes(),
        theirs_account.verifying_key().to_bytes(),
    ]))
    .await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    let other = Db::open_as(
        OpenOptions::new(LOCK).in_memory().relay(&relay.url()),
        [OTHER; 32],
        [OTHER ^ 0x80; 32],
        theirs_account,
    )
    .await
    .unwrap();
    let first = now(other.spaces().create()).unwrap();
    let second = now(other.spaces().create()).unwrap();
    let add = |space: &crate::Space, invitation: &crate::Invitation| {
        let options = AddMember {
            role: Role::Writer,
            fingerprint: Some(invitation.fingerprint()),
        };
        now(space.members().add(invitation, options)).unwrap();
    };
    let laptops = now(laptop.invitation());
    add(&first, &laptops);
    add(&second, &laptops);
    synced(&other).await;
    eventually("the laptop records both spaces", || {
        let ids: Vec<SpaceId> = listed(&laptop).spaces.iter().map(|s| s.id).collect();
        ids.contains(&first.id()) && ids.contains(&second.id())
    })
    .await;
    synced(&laptop).await;
    let phone = waiting(&relay.url()).await;
    let mut stream = phone.account().spaces().subscribe();
    assert_eq!(next(&mut stream).await, listed(&phone));
    pair(&laptop, &phone).await;
    let held = |list: &AccountSpaceList, space: SpaceId| {
        list.spaces.iter().any(|s| s.id == space && s.held)
    };
    let recorded = |list: &AccountSpaceList, space: SpaceId| {
        list.spaces.iter().any(|s| s.id == space && !s.held)
    };
    let seen = until(&mut stream, |list| {
        list.caught_up && recorded(list, first.id()) && recorded(list, second.id())
    })
    .await;
    assert!(seen.iter().all(|list| !held(list, first.id())));

    let phones = now(phone.invitation());
    add(&first, &phones);
    synced(&other).await;
    let seen = until(&mut stream, |list| held(list, first.id())).await;
    assert!(!held(seen.last().unwrap(), second.id()));

    add(&second, &phones);
    synced(&other).await;
    until(&mut stream, |list| held(list, second.id())).await;
    assert!(held(&listed(&phone), first.id()));
}

#[tokio::test(flavor = "multi_thread")]
async fn caught_up_turns_true_once_the_account_space_caught_up() {
    let relay = LocalRelay::start().await;
    let laptop = open(LAPTOP, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    let phone = waiting(&relay.url()).await;
    let mut stream = phone.account().spaces().subscribe();
    assert!(!next(&mut stream).await.caught_up);

    pair(&laptop, &phone).await;

    until(&mut stream, |list| list.caught_up).await;
    let account_space = crate::account::space(&crate::db::lock(&phone.inner)).unwrap();
    let status = handle(&phone, account_space).status().current();
    assert!(status.initial_sync_complete);
    assert_eq!(status.behind, 0);
}

#[tokio::test]
async fn without_a_relay_nothing_has_caught_up() {
    let db = Db::open(OpenOptions::new(LOCK).in_memory()).await.unwrap();
    let space = now(db.spaces().create()).unwrap();

    let list = listed(&db);

    assert_eq!(spaces(&list), vec![(space.id(), true)]);
    assert!(!list.caught_up);
}
