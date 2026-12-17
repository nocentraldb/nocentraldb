//! Pairing a device without a scan, through the account's pairing mailbox
//! (RFC 0019, "A request without a scan" and "In the SDK"): the new device
//! posts a request sealed to the mailbox key, a device of the account that
//! follows the mailbox shows it, the person types two of the new device's
//! fingerprint words, and the answer comes back sealed to the new device.

use std::time::Duration;

use futures_util::StreamExt;

use super::support::*;
use crate::db::{Db, OpenOptions};
use crate::error::ErrorCode;
use crate::mailbox::IncomingPairing;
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

/// The request `db` posts to the account `identity`, once a device of the
/// account follows the mailbox: until then, the relay holds no record and
/// answers `unknown_mailbox`.
async fn posted(db: &Db, identity: &str) -> crate::PairingRequest {
    let start = std::time::Instant::now();
    loop {
        match db.account().request_pairing(identity).await {
            Ok(request) => return request,
            Err(error) if error.code() == ErrorCode::UnknownMailbox => {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "no mailbox in time"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error:?}"),
        }
    }
}

/// The next list of requests the stream yields that holds `count`.
async fn requests(
    stream: &mut (impl futures_core::Stream<Item = Vec<IncomingPairing>> + Unpin),
    count: usize,
) -> Vec<IncomingPairing> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let list = stream.next().await.expect("the stream goes on");
            if list.len() == count {
                return list;
            }
        }
    })
    .await
    .expect("the requests in time")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_without_a_scan_once_the_person_types_two_of_its_words() {
    let relay = LocalRelay::server(None).await;
    let (laptop, project) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    assert!(requests(&mut followed, 0).await.is_empty());

    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let invitation = now(phone.invitation());
    assert_eq!(request.fingerprint(), invitation.fingerprint());
    assert_eq!(
        request.fingerprint_words(),
        invitation.fingerprint().words()
    );

    let shown = requests(&mut followed, 1).await;
    let chosen = &shown[0];
    assert_eq!(chosen.kind(), PairKind::Device);
    assert_eq!(chosen.fingerprint(), request.fingerprint());
    assert_eq!(chosen.fingerprint_words(), request.fingerprint_words());
    assert_eq!(chosen.until(), request.until());
    assert!(chosen.posted_at() < chosen.until());

    let [first, second] = chosen.challenge();
    assert!((1..=32).contains(&first) && first < second && second <= 32);
    assert_eq!(chosen.challenge(), [first, second], "the same positions");
    let words = request.fingerprint_words();
    let typed_first = words[first - 1].to_uppercase();
    let typed_second = format!("  {} ", words[second - 1]);
    let wrong = chosen.accept(["wrong", &typed_second]).await.unwrap_err();
    assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    assert!(wrong.to_string().contains(&first.to_string()));
    assert!(!wrong.to_string().contains("wrong"), "never a word");

    let accepted = chosen.accept([&typed_first, &typed_second]).await.unwrap();
    let added: Vec<_> = accepted.added.iter().map(|(space, _)| *space).collect();
    assert_eq!(added, [project.id()]);
    assert!(accepted.ask_admins.is_empty());

    let notices = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("completed in time")
        .unwrap();
    assert_eq!(notices[0].code, NoticeCode::DevicePaired);
    assert_eq!(phone.account().identity(), Some(identity));
    assert!(
        requests(&mut followed, 0).await.is_empty(),
        "the request closed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_pairs_through_the_mailbox_as_an_agent() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let agent = Db::open(
        OpenOptions::new(LOCK)
            .in_memory()
            .relay(&relay.url())
            .pairing()
            .agent(),
    )
    .await
    .unwrap();
    let request = posted(&agent, &identity).await;
    let shown = requests(&mut followed, 1).await;
    assert_eq!(shown[0].kind(), PairKind::Agent);
    assert_eq!(shown[0].member_id(), agent.member(), "the agent's own id");
    let [first, second] = shown[0].challenge();
    let words = request.fingerprint_words();
    shown[0]
        .accept([words[first - 1], words[second - 1]])
        .await
        .unwrap();
    let notices = request.completed().await.unwrap();
    assert_eq!(notices[0].code, NoticeCode::AgentPaired);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_declined_request_fails_its_completion_and_leaves_the_list() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let shown = requests(&mut followed, 1).await;
    shown[0].decline().await.unwrap();
    let failed = request.completed().await.unwrap_err();
    assert_eq!(failed.code(), ErrorCode::PairingDeclined);
    assert!(requests(&mut followed, 0).await.is_empty());
    assert_eq!(phone.account().identity(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_withdrawn_request_leaves_the_list() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    requests(&mut followed, 1).await;
    request.withdraw().await.unwrap();
    assert!(requests(&mut followed, 0).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_already_answered_is_accepted_no_more() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let shown = requests(&mut followed, 1).await;
    shown[0].decline().await.unwrap();
    let [first, second] = shown[0].challenge();
    let words = request.fingerprint_words();
    let late = shown[0]
        .accept([words[first - 1], words[second - 1]])
        .await
        .unwrap_err();
    assert_eq!(late.code(), ErrorCode::PairingExpired);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_identity_that_is_not_64_hex_digits_is_refused_before_the_relay() {
    let relay = LocalRelay::server(None).await;
    let phone = waiting(&relay.url()).await;
    for identity in ["", "abc", &"g".repeat(64), &"a".repeat(63)] {
        let refused = phone.account().request_pairing(identity).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidValue, "{identity:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_the_relay_holds_no_mailbox_for_is_unknown_mailbox() {
    let relay = LocalRelay::server(None).await;
    let phone = waiting(&relay.url()).await;
    let refused = phone
        .account()
        .request_pairing(&"ab".repeat(32))
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::UnknownMailbox);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_whose_devices_never_followed_has_no_mailbox_record() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let phone = waiting(&relay.url()).await;
    let refused = phone
        .account()
        .request_pairing(&identity)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::UnknownMailbox);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_that_is_not_waiting_to_be_paired_requests_nothing() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let refused = laptop
        .account()
        .request_pairing(&identity)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_request_while_one_is_open_is_refused_on_the_device() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _) = laptop(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let _followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let first = posted(&phone, &identity).await;
    let second = phone
        .account()
        .request_pairing(&identity)
        .await
        .unwrap_err();
    assert_eq!(second.code(), ErrorCode::NotAllowed);
    first.withdraw().await.unwrap();
    posted(&phone, &identity).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_database_without_the_account_key_follows_no_requests() {
    let relay = LocalRelay::server(None).await;
    let phone = waiting(&relay.url()).await;
    let refused = phone.account().pairing_requests().unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    let agent = Db::open(
        OpenOptions::new(LOCK)
            .in_memory()
            .relay(&relay.url())
            .pairing()
            .agent(),
    )
    .await
    .unwrap();
    let refused = agent.account().pairing_requests().unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    let alone = Db::open_as(
        OpenOptions::new(LOCK).in_memory(),
        [LAPTOP; 32],
        [LAPTOP ^ 0x80; 32],
        account(),
    )
    .await
    .unwrap();
    let refused = alone.account().pairing_requests().unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
}
