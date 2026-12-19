//! The order of the mailbox's `accept` (RFC 0019, "A request without a
//! scan", step 8; RFC 0010, "Pairing the same member again"; Carsten,
//! 2026-12-19, NOC-1005 D): the device answers first and adds the new
//! device only once the relay took the answer, as the one-scan way does
//! since NOC-927, trying a failed add again inside the call. When the relay
//! refuses the answer, the device declines the request and adds nothing.

use std::time::Duration;

use ncdb_core::view::PairingChallengeRecord;

use super::pairing_challenge::{asked, laptop_on_disk, posted, requests, shown, waiting};
use super::support::*;
use crate::db::Db;
use crate::error::ErrorCode;
use crate::members::NoticeCode;
use crate::pairing::PairKind;

/// Whether `member` is a member of the first app space of `db`.
async fn is_member(db: &Db, member: crate::MemberId) -> bool {
    let project = db.spaces().list().await.unwrap()[0].id;
    let members = handle(db, project.0).members().list().await.unwrap();
    members.iter().any(|m| m.id == member)
}

fn failed_add() -> crate::error::Error {
    crate::error::Error::new(ErrorCode::StorageFailed, "an add the test made fail")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_between_the_kept_record_and_the_challenge_declines_and_adds_nothing() {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    // The device kept its record and stopped before the relay got the
    // challenge.
    let invitation = now(phone.invitation());
    let words = invitation.fingerprint().words();
    let record = PairingChallengeRecord {
        request: chosen.id(),
        sealed: chosen.sealed().to_vec(),
        invitation: invitation.bytes(),
        posted_at: 1,
        until: u64::MAX / 2,
        positions: [3, 17],
        wrong_answers: 0,
    };
    assert!(laptop.lock().view.keep_pairing_challenge(&record).unwrap());
    drop((chosen, followed));
    drop(laptop);

    let laptop = laptop_on_disk(&dir, &relay.url(), false).await;
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let restored = requests(&mut followed, 1).await.remove(0);
    let refused = restored.accept([words[2], words[16]]).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::PairingDeclined);
    assert!(!is_member(&laptop, phone.member()).await, "nothing added");
    let completed = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(completed.code(), ErrorCode::PairingDeclined);
}

#[tokio::test(flavor = "multi_thread")]
async fn when_another_device_challenged_the_relay_refuses_the_answer_and_nothing_is_added() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, request, chosen, _followed) = asked(&relay).await;
    // A second device of the account challenges the request first.
    let desk = open(2, &relay.url()).await;
    let mut on_desk = desk.account().pairing_requests().unwrap().subscribe();
    let at_desk = requests(&mut on_desk, 1).await.remove(0);
    at_desk.challenge().await.unwrap();
    // The laptop holds a record of its own, which it takes for the
    // relay's, as after a replay it saw before the desk's challenge.
    let invitation = now(phone.invitation());
    let words = invitation.fingerprint().words();
    let record = PairingChallengeRecord {
        request: chosen.id(),
        sealed: chosen.sealed().to_vec(),
        invitation: invitation.bytes(),
        posted_at: 1,
        until: u64::MAX / 2,
        positions: [3, 17],
        wrong_answers: 0,
    };
    {
        let mut inner = laptop.lock();
        assert!(inner.view.keep_pairing_challenge(&record).unwrap());
        let sync = inner.sync.as_mut().unwrap();
        sync.mailbox
            .incoming
            .insert(chosen.id(), chosen.received().clone());
        sync.mailbox.taken.insert(chosen.id());
    }

    let refused = chosen.accept([words[2], words[16]]).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::PairingDeclined);
    assert!(!is_member(&laptop, phone.member()).await, "nothing added");
    // The desk still pairs it with the words the phone shows.
    let shown = shown(&request).await;
    at_desk.accept(shown).await.unwrap();
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_add_that_fails_once_after_the_relay_took_the_answer_succeeds_in_the_same_call() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, request, chosen, _followed) = asked(&relay).await;
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    crate::pairing::fail_next_adds(phone.member(), 1, failed_add());
    let accepted = chosen.accept(words).await.unwrap();
    assert_eq!(accepted.added.len(), 1);
    assert!(is_member(&laptop, phone.member()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_after_the_relay_took_the_answer_and_before_the_add_leaves_pair_to_add_it() {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    let invitation = now(phone.invitation());
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    // Every add fails, as when the device stops after the relay took the
    // answer and before it added the new device.
    crate::pairing::fail_next_adds(phone.member(), u32::MAX, failed_add());
    let failed = chosen.accept(words).await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::StorageFailed);
    // The new device holds its answer.
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
    drop((chosen, followed));
    drop(laptop);

    let laptop = laptop_on_disk(&dir, &relay.url(), false).await;
    assert!(!is_member(&laptop, phone.member()).await);
    let account = laptop.account();
    let open_requests = account.pairing_requests().unwrap().current();
    assert!(open_requests.is_empty(), "the request closed");
    assert!(laptop.lock().view.pairing_challenges().unwrap().is_empty());
    // As after the one-scan way, `pair` with the new device's invitation
    // adds it (NOC-927).
    crate::pairing::fail_next_adds(phone.member(), 0, failed_add());
    let paired = now(laptop.account().pair(PairKind::Device, &invitation)).unwrap();
    assert_eq!(paired.added.len(), 1);
    assert!(is_member(&laptop, phone.member()).await);
}
