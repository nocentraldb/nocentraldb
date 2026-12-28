//! Pairing with one scan, the answer through the account's pairing mailbox
//! (RFC 0019, "One scan, the answer through the mailbox" and "In the
//! SDK"): the new device waits for an answer from the account the app
//! named, a device of the account scans its invitation, pairs it and sends
//! the answer through the relay, sealed to the new device.

use std::time::Duration;

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::members::NoticeCode;
use crate::pairing::PairKind;

/// The laptop, the account's first device.
const LAPTOP: Who = 1;

/// A new database waiting to be paired, syncing with the relay at `url`.
async fn waiting(url: &str) -> Db {
    Db::open(OpenOptions::new(LOCK).in_memory().relay(url).pairing())
        .await
        .expect("the test lock opens")
}

/// The laptop with an app space, which the relay holds, so that it serves
/// the account's mailbox.
async fn laptop(relay: &LocalRelay) -> (Db, crate::Space) {
    let laptop = open(LAPTOP, &relay.url()).await;
    let project = now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    (laptop, project)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_with_one_scan_and_the_answer_through_the_relay() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();

    let phone = waiting(&relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    assert!(wait.until().as_millis() > crate::clock::now_millis() as i64);
    let scanned = now(phone.invitation());

    let paired = laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap();
    let added: Vec<_> = paired.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, [project.id()]);
    assert!(paired.ask_admins.is_empty());

    let notices = tokio::time::timeout(Duration::from_secs(10), wait.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
    assert_eq!(phone.account().identity(), Some(identity));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_pairs_with_one_scan_as_an_agent() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let agent = Db::open(
        OpenOptions::new(LOCK)
            .in_memory()
            .relay(&relay.url())
            .pairing()
            .agent(),
    )
    .await
    .unwrap();
    let wait = agent.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(agent.invitation());
    laptop
        .account()
        .pair_through_relay(PairKind::Agent, &scanned)
        .await
        .unwrap();
    let notices = wait.completed().await.unwrap();
    assert_eq!(notices[0].code, NoticeCode::AgentPaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_to_a_device_that_does_not_wait_is_pairing_expired_and_adds_it_to_no_space() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let phone = waiting(&relay.url()).await;
    let scanned = now(phone.invitation());
    let refused = laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::PairingExpired);
    assert_eq!(refused.reason(), Some("notWaiting"));
    // The relay takes the answer before anything is added, so a code
    // scanned by mistake makes nobody a member (NOC-927).
    let members = now(project.members().list()).unwrap();
    assert!(!members.iter().any(|member| member.id == scanned.member()));
    synced(&laptop).await;
    let members = now(project.members().list()).unwrap();
    assert!(!members.iter().any(|member| member.id == scanned.member()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scanned_device_that_waits_is_a_member_of_the_spaces_once_the_call_returns() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    let _wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(phone.invitation());
    laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap();
    let members = now(project.members().list()).unwrap();
    assert!(members.iter().any(|member| member.id == scanned.member()));
}

/// The error of an add a test makes fail.
fn failed_add() -> crate::error::Error {
    crate::error::Error::new(ErrorCode::StorageFailed, "an add the test made fail")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_add_that_fails_once_after_the_relay_took_the_answer_succeeds_in_the_same_call() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(phone.invitation());
    // The first add fails once the relay took the answer: the SDK tries
    // it again inside the call, so the app never asks the person to
    // retry (NOC-942, NOC-938).
    crate::pairing::fail_next_adds(scanned.member(), 1, failed_add());
    let paired = laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap();
    let added: Vec<_> = paired.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, [project.id()]);
    let members = now(project.members().list()).unwrap();
    assert!(members.iter().any(|member| member.id == scanned.member()));
    let notices = tokio::time::timeout(Duration::from_secs(10), wait.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_add_that_keeps_failing_fails_the_call_and_pair_adds_the_rest() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    let _wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(phone.invitation());
    crate::pairing::fail_next_adds(scanned.member(), u32::MAX, failed_add());
    let failed = laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap_err();
    assert_eq!(failed.code(), ErrorCode::StorageFailed);
    crate::pairing::fail_next_adds(scanned.member(), 0, failed_add());
    let paired = now(laptop.account().pair(PairKind::Device, &scanned)).unwrap();
    let added: Vec<_> = paired.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, [project.id()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_device_takes_no_answer_from_another_account() {
    let other = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
    let allowed = std::collections::BTreeSet::from([other.verifying_key().to_bytes()]);
    let relay = LocalRelay::server_for(None, allowed).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let options = OpenOptions::new(LOCK).in_memory().relay(&relay.url());
    let stranger = Db::open_as(options, [0x43; 32], [0xc3; 32], other)
        .await
        .unwrap();
    now(stranger.spaces().create()).unwrap();
    synced(&stranger).await;

    let phone = waiting(&relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    let scanned = now(phone.invitation());
    let refused = stranger
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::PairingExpired);
    assert_eq!(phone.account().identity(), None);

    laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap();
    wait.completed().await.unwrap();
    assert_eq!(phone.account().identity(), Some(identity));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_withdrawn_wait_fails_its_completion_and_takes_no_answer() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    let wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    wait.withdraw().await.unwrap();
    let failed = wait.completed().await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::PairingExpired);
    assert_eq!(failed.reason(), Some("withdrawn"));
    let scanned = now(phone.invitation());
    let refused = laptop
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::PairingExpired);
    assert_eq!(refused.reason(), Some("notWaiting"));
    let again = phone.account().wait_for_pairing(&identity).await;
    assert!(again.is_ok(), "a new wait after a withdrawal");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_with_an_identity_that_is_not_64_hex_digits_is_refused_before_the_relay() {
    let relay = LocalRelay::server(None).await;
    let phone = waiting(&relay.url()).await;
    for identity in ["", "abc", &"g".repeat(64), &"a".repeat(63)] {
        let refused = phone
            .account()
            .wait_for_pairing(identity)
            .await
            .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{identity:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_for_an_account_the_relay_does_not_serve_is_unknown_mailbox() {
    let relay = LocalRelay::server(None).await;
    let phone = waiting(&relay.url()).await;
    let refused = phone
        .account()
        .wait_for_pairing(&"ab".repeat(32))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::UnknownMailbox);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wait_needs_no_device_of_the_account_to_have_followed() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    assert!(phone.account().wait_for_pairing(&identity).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_wait_or_request_while_one_is_open_is_refused_on_the_device() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    let _wait = phone.account().wait_for_pairing(&identity).await.unwrap();
    let second = phone
        .account()
        .wait_for_pairing(&identity)
        .await
        .unwrap_err();
    assert_eq!(second.code(), ErrorCode::NotAllowed);
    let request = phone
        .account()
        .request_pairing(&identity)
        .await
        .unwrap_err();
    assert_eq!(request.code(), ErrorCode::NotAllowed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_that_is_not_waiting_to_be_paired_waits_for_nothing() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let refused = laptop
        .account()
        .wait_for_pairing(&identity)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_device_that_holds_the_account_key_and_syncs_pairs_through_the_relay() {
    let relay = LocalRelay::server(None).await;
    let phone = waiting(&relay.url()).await;
    let other = waiting(&relay.url()).await;
    let scanned = now(other.invitation());
    let refused = phone
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    let alone = Db::open_as(
        OpenOptions::new(LOCK).in_memory(),
        [LAPTOP; 32],
        [LAPTOP ^ 0x80; 32],
        account(),
    )
    .await
    .unwrap();
    let refused = alone
        .account()
        .pair_through_relay(PairKind::Device, &scanned)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
}
