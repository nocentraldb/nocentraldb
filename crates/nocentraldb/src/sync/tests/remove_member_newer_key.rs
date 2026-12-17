//! `Account::remove_member` on a device whose account space records a
//! newer account key than the one it holds (NOC-938; RFC 0009, "Accounts
//! and devices"; RFC 0010, "Losing a device"). The device takes the newer
//! key first, from the account space it holds or after the next sync,
//! waiting a bounded time, and then removes the member on top of it, with
//! the number after the newer key's. Only when it cannot take the key in
//! time is the call refused, with `AccountKeyNotTaken`, and nothing is
//! written.
//!
//! Another device's renewal is played by calling [`account::renew`] on the
//! tablet: that records a statement and hands its key to every other
//! device of the account, while the tablet keeps its old key and gets
//! none, the state of a device whose newer key no device handed it yet.

use std::time::Duration;

use ncdb_core::recovery::RecoveryCode;

use super::remove_member::*;
use super::support::*;
use crate::account;
use crate::db::{Db, lock};
use crate::error::ErrorCode;
use crate::id::SpaceId;
use crate::keys;
use crate::members::{Notice, Role};

/// A fourth device of the account, which the laptop removes.
const SPARE: Who = 6;

/// The account's devices after the tablet renewed the account key to
/// number 2, which the laptop took through its sync while the tablet
/// still holds key 1.
struct Renewed {
    laptop: Db,
    phone: Db,
    tablet: Db,
    spare: Db,
    shared: SpaceId,
    /// What the laptop held before it took key 2.
    laptop_before: keys::Account,
}

/// The laptop, phone and tablet of [`devices`], the spare in the account
/// space too, and the tablet's renewal to the account key 2.
async fn renewed_by_tablet(relay: &LocalRelay) -> Renewed {
    let (laptop, phone, tablet, shared) = devices(relay).await;
    let spare = open_joining(SPARE, &relay.url()).await;
    add(&laptop, account_space(&laptop), &spare, Role::Admin);
    synced(&laptop).await;
    let id = member_id(&spare);
    eventually("the tablet reads the spare's record", || {
        account::members(&lock(&tablet.inner))
            .unwrap()
            .iter()
            .any(|m| m.member == id)
    })
    .await;
    let laptop_before = lock(&laptop.inner).account.clone();
    let recovery = RecoveryCode::parse(&words()).unwrap().recovery_key();
    account::renew(&mut lock(&tablet.inner), &recovery, 2).unwrap();
    synced(&tablet).await;
    eventually("the laptop takes the account key 2", || {
        held(&laptop).0.number == 2
    })
    .await;
    Renewed {
        laptop,
        phone,
        tablet,
        spare,
        shared,
        laptop_before,
    }
}

fn statement_numbers(db: &Db) -> Vec<u64> {
    account::statements(&lock(&db.inner))
        .unwrap()
        .iter()
        .map(|s| s.number)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_key_the_account_space_hands_this_device_is_taken_and_the_member_removed() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    // The laptop holds key 1 again, as a device does that read the newer
    // statement and its sealed key but has not taken the key yet.
    r.laptop.sync().pause().await;
    lock(&r.laptop.inner).account = r.laptop_before.clone();
    assert_eq!(held(&r.laptop).0.number, 1);

    let removed = r
        .laptop
        .account()
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap();

    assert_eq!(removed.notice, Notice::ACCOUNT_KEY_RENEWED);
    assert_eq!(
        held(&r.laptop).0.number,
        3,
        "the number after the newer key's"
    );
    assert_eq!(statement_numbers(&r.laptop), [2, 3]);
    assert_eq!(role_in(&r.laptop, r.shared, member_id(&r.phone)), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_key_that_arrives_with_the_next_sync_is_taken_and_the_member_removed() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    // The tablet records statement 2 and holds no key for it. While it is
    // offline, the laptop removes the spare with key 3, which it hands to
    // the tablet through the account space.
    r.tablet.sync().pause().await;
    r.laptop
        .account()
        .remove_member(member(&r.spare), &words())
        .await
        .unwrap();
    synced(&r.laptop).await;

    let (account, phone, code) = (r.tablet.account(), member(&r.phone), words());
    let (removed, ()) = tokio::join!(account.remove_member(phone, &code), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        r.tablet.sync().resume().await;
    });

    assert_eq!(removed.unwrap().notice, Notice::ACCOUNT_KEY_RENEWED);
    assert_eq!(held(&r.tablet).0.number, 4, "the number after key 3");
    // The tablet is a writer of the shared space, so the laptop removes
    // the phone there; the account space records it removed.
    let lost = member_id(&r.phone);
    let records = account::members(&lock(&r.tablet.inner)).unwrap();
    assert!(records.iter().any(|m| m.member == lost && m.removed));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_key_not_taken_in_time_is_account_key_not_taken_and_nothing_is_written() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    // No device hands the tablet key 2.
    if let Some(sync) = lock(&r.tablet.inner).sync.as_mut() {
        sync.account_key_wait = Duration::from_millis(300);
    }
    let before = held(&r.tablet);

    let refused = r
        .tablet
        .account()
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();

    assert_eq!(refused.code(), ErrorCode::AccountKeyNotTaken);
    assert_eq!(held(&r.tablet), before);
    assert_eq!(statement_numbers(&r.tablet), [2]);
    let lost = member_id(&r.phone);
    let records = account::members(&lock(&r.tablet.inner)).unwrap();
    assert!(records.iter().any(|m| m.member == lost && !m.removed));
    assert!(role_in(&r.tablet, r.shared, lost).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_the_account_space_records_removed_is_refused_at_once_with_not_allowed() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    // The tablet records statement 2, holds no key for it, and reads its
    // own record marked removed: no device will ever hand it the key.
    r.tablet.mark_self_removed().unwrap();
    let before = held(&r.tablet);

    let start = std::time::Instant::now();
    let refused = r
        .tablet
        .account()
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();

    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    assert_eq!(
        refused.to_string(),
        crate::texts::error::DEVICE_REMOVED_FROM_ACCOUNT
    );
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "refused at once, without waiting for a key"
    );
    assert_eq!(held(&r.tablet), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_only_the_relay_stopped_serving_waits_for_the_key_and_is_account_key_not_taken() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    // The tablet records statement 2 and holds no key for it. The relay
    // answers that it no longer serves the tablet the account space, an
    // answer no account signed; the tablet's own record is not removed.
    r.tablet.sync().pause().await;
    let account = account_space(&r.tablet);
    {
        let mut inner = lock(&r.tablet.inner);
        let sync = inner.sync.as_mut().unwrap();
        sync.stopped.insert(account.0);
        sync.account_key_wait = Duration::from_millis(100);
    }

    let refused = r
        .tablet
        .account()
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();

    assert_eq!(refused.code(), ErrorCode::AccountKeyNotTaken);
}

/// Moves the first refusal `db` recorded for removing `lost` to `ago`
/// before now, as if that much time had passed since: the test drives
/// the time the bound checks instead of waiting for it.
fn first_refused_ago(db: &Db, lost: [u8; 32], ago: Duration) {
    let mut inner = lock(&db.inner);
    let first = inner
        .removals_refused
        .get_mut(&lost)
        .expect("a first refusal recorded");
    *first = crate::sync::time::Instant::now()
        .checked_sub(ago)
        .expect("the clock reaches that far back");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_still_not_done_two_minutes_after_the_first_refusal_is_removal_overdue() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    // No device hands the tablet key 2. The bound is the real 2 minutes;
    // the test moves the first refusal back instead of waiting.
    let bound = {
        let mut inner = lock(&r.tablet.inner);
        let sync = inner.sync.as_mut().unwrap();
        sync.account_key_wait = Duration::from_millis(50);
        sync.removal_overdue
    };
    let before = held(&r.tablet);
    let lost = member_id(&r.phone);
    let account = r.tablet.account();
    let first = account
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();
    assert_eq!(first.code(), ErrorCode::AccountKeyNotTaken);
    first_refused_ago(&r.tablet, lost, bound - Duration::from_secs(30));
    let again = account
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();
    assert_eq!(
        again.code(),
        ErrorCode::AccountKeyNotTaken,
        "within the bound"
    );

    first_refused_ago(&r.tablet, lost, bound);
    let overdue = account
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();

    assert_eq!(overdue.code(), ErrorCode::RemovalOverdue);
    assert_eq!(held(&r.tablet), before);
    assert_eq!(statement_numbers(&r.tablet), [2]);
    let records = account::members(&lock(&r.tablet.inner)).unwrap();
    assert!(records.iter().any(|m| m.member == lost && !m.removed));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_that_succeeds_forgets_its_first_refusal() {
    let relay = LocalRelay::start().await;
    let r = renewed_by_tablet(&relay).await;
    if let Some(sync) = lock(&r.tablet.inner).sync.as_mut() {
        sync.account_key_wait = Duration::from_millis(50);
    }
    let lost = member_id(&r.phone);
    let account = r.tablet.account();
    let refused = account
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::AccountKeyNotTaken);
    assert!(lock(&r.tablet.inner).removals_refused.contains_key(&lost));

    // The laptop removes the spare with key 3, which it hands the tablet.
    r.laptop
        .account()
        .remove_member(member(&r.spare), &words())
        .await
        .unwrap();
    synced(&r.laptop).await;
    eventually("the tablet takes the account key 3", || {
        held(&r.tablet).0.number == 3
    })
    .await;
    account
        .remove_member(member(&r.phone), &words())
        .await
        .unwrap();

    assert!(lock(&r.tablet.inner).removals_refused.is_empty());
}
