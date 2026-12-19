//! The order of the mailbox's `accept` (RFC 0019, "A request without a
//! scan", step 8; RFC 0010, "Pairing the same member again"; Carsten,
//! 2026-12-19, NOC-1005 D): the device answers first and adds the new
//! device only once the relay took the answer, as the one-scan way does
//! since NOC-927, trying a failed add again inside the call. When the relay
//! refuses the answer, the device declines the request and adds nothing.
//! It keeps the add it owes from before it sends the answer until the add
//! succeeds, and tries it again on its next open and connection (pm,
//! 2026-12-19, NOC-935).

use std::time::Duration;

use ncdb_core::view::PairingChallengeRecord;

use super::pairing_challenge::{asked, laptop_on_disk, posted, requests, shown, waiting};
use super::support::*;
use crate::db::Db;
use crate::error::ErrorCode;
use crate::members::NoticeCode;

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
        answered_at: None,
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
    let (laptop, phone, request, chosen, mut followed) = asked(&relay).await;
    // A second device of the account challenges the request first.
    let desk = open(2, &relay.url()).await;
    let mut on_desk = desk.account().pairing_requests().unwrap().subscribe();
    let at_desk = requests(&mut on_desk, 1).await.remove(0);
    at_desk.challenge().await.unwrap();
    // The laptop sees the request closed as challenged before it plants
    // its own record, which the close would otherwise forget.
    requests(&mut followed, 0).await;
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
        answered_at: None,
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
    // Nor does it keep an add to try again.
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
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
async fn a_restart_after_the_relay_took_the_answer_and_before_the_add_adds_it_on_the_next_open() {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    // Every add fails, as when the device stops after the relay took the
    // answer and before it added the new device.
    crate::pairing::fail_next_adds(phone.member(), u32::MAX, failed_add());
    let failed = chosen.accept(words).await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::StorageFailed);
    // The new device holds its answer, and the laptop keeps the add it
    // owes it.
    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
    assert_eq!(laptop.lock().view.answered_pairings().unwrap().len(), 1);
    drop((chosen, followed));
    drop(laptop);

    // The app holds no invitation: the SDK adds the new device by itself
    // when the database opens again (pm, 2026-12-19, NOC-935).
    crate::pairing::fail_next_adds(phone.member(), 0, failed_add());
    let laptop = laptop_on_disk(&dir, &relay.url(), false).await;
    assert!(
        is_member(&laptop, phone.member()).await,
        "added without pair"
    );
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
    let open_requests = laptop.account().pairing_requests().unwrap().current();
    assert!(open_requests.is_empty(), "the request closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_add_that_still_fails_after_the_answer_is_tried_again_on_the_next_connection() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, request, chosen, _followed) = asked(&relay).await;
    chosen.challenge().await.unwrap();
    let words = shown(&request).await;
    crate::pairing::fail_next_adds(phone.member(), u32::MAX, failed_add());
    let failed = chosen.accept(words).await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::StorageFailed);
    assert!(!is_member(&laptop, phone.member()).await);

    // The next connection to the relay tries the add again.
    crate::pairing::fail_next_adds(phone.member(), 0, failed_add());
    laptop.sync().pause().await;
    laptop.sync().resume().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !is_member(&laptop, phone.member()).await {
        assert!(tokio::time::Instant::now() < deadline, "added in time");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_owed_add_stays_while_it_fails_and_one_that_can_never_succeed_is_forgotten() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, _request, chosen, _followed) = asked(&relay).await;
    let invitation = now(phone.invitation());
    let answered = |request: [u8; 16], invitation: Vec<u8>| PairingChallengeRecord {
        request,
        sealed: vec![0; 317],
        invitation,
        posted_at: 1,
        until: 2,
        positions: [3, 17],
        wrong_answers: 0,
        answered_at: Some(3),
    };
    {
        let mut inner = laptop.lock();
        let view = &mut inner.view;
        assert!(
            view.keep_pairing_challenge(&answered(chosen.id(), invitation.bytes()))
                .unwrap()
        );
        // An invitation that does not read can never be added.
        assert!(
            view.keep_pairing_challenge(&answered([9; 16], vec![1, 2, 3]))
                .unwrap()
        );
    }
    crate::pairing::fail_next_adds(phone.member(), u32::MAX, failed_add());
    crate::pairing::add_owed(&mut laptop.lock());
    let owed = laptop.lock().view.answered_pairings().unwrap();
    assert_eq!(owed, vec![(chosen.id(), invitation.bytes())]);
    assert!(!is_member(&laptop, phone.member()).await);

    crate::pairing::fail_next_adds(phone.member(), 0, failed_add());
    crate::pairing::add_owed(&mut laptop.lock());
    assert!(laptop.lock().view.answered_pairings().unwrap().is_empty());
    assert!(is_member(&laptop, phone.member()).await);
}
