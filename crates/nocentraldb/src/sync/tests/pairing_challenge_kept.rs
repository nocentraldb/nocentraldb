//! What the account's device keeps of a challenge (RFC 0019, "The
//! challenge"; pm, 2026-12-17 and 2026-12-19, NOC-934 and NOC-935): `accept`
//! checks only against a challenge the relay took from this device, a kept
//! record it cannot read declines the request instead of reading a word
//! outside the list, and the wrong pairs of words still count after a
//! restart.

use std::time::Duration;

use ncdb_core::view::PairingChallengeRecord;

use super::pairing_challenge::{asked, laptop_on_disk, posted, requests, shown, waiting};
use super::support::*;
use crate::error::ErrorCode;

#[tokio::test(flavor = "multi_thread")]
async fn accept_needs_the_relay_to_have_taken_this_devices_challenge() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, _request, chosen, _followed) = asked(&relay).await;
    let project = laptop.spaces().list().await.unwrap()[0].id;
    // A record kept before the relay took the challenge, as when the
    // device stops between writing it and the relay's answer.
    let invitation = now(phone.invitation());
    let words = invitation.fingerprint().words();
    let record = PairingChallengeRecord {
        request: chosen.id(),
        sealed: vec![0; 317],
        invitation: invitation.bytes(),
        posted_at: 1,
        until: u64::MAX / 2,
        positions: [3, 17],
        wrong_answers: 0,
        answered_at: None,
    };
    assert!(laptop.lock().view.keep_pairing_challenge(&record).unwrap());

    let refused = chosen.accept([words[2], words[16]]).await.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotAllowed);
    let members = handle(&laptop, project.0).members().list().await.unwrap();
    assert!(
        members.iter().all(|m| m.id != phone.member()),
        "the phone was not added"
    );
}

/// A laptop on disk whose kept challenge gets `first` and `second` as its
/// positions before the person accepts: the request is declined.
async fn a_stored_position(first: i64, second: i64) {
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
    rusqlite::Connection::open(dir.0.join("laptop").join(crate::db::DATABASE_FILE))
        .unwrap()
        .execute(
            "UPDATE pairing_challenges SET first = ?1, second = ?2",
            [first, second],
        )
        .unwrap();

    let declined = chosen.accept(words).await.unwrap_err();
    assert_eq!(
        declined.code(),
        ErrorCode::PairingDeclined,
        "{first} {second}"
    );
    let completed = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(completed.code(), ErrorCode::PairingDeclined);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_position_0_declines_the_request() {
    a_stored_position(0, 17).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_position_33_declines_the_request() {
    a_stored_position(3, 33).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_keeps_the_count_of_wrong_pairs_of_words() {
    let relay = LocalRelay::server(None).await;
    let dir = TempDir::new();
    let laptop = laptop_on_disk(&dir, &relay.url(), true).await;
    let identity = laptop.account().identity().unwrap();
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    let chosen = requests(&mut followed, 1).await.remove(0);
    chosen.challenge().await.unwrap();
    for _ in 0..2 {
        let wrong = chosen.accept(["wrong", "wrong"]).await.unwrap_err();
        assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    }
    drop((chosen, followed));
    drop(laptop);

    let laptop = laptop_on_disk(&dir, &relay.url(), false).await;
    let mut followed = laptop.account().pairing_requests().unwrap().subscribe();
    let restored = requests(&mut followed, 1).await.remove(0);
    let third = restored.accept(["wrong", "wrong"]).await.unwrap_err();
    assert_eq!(third.code(), ErrorCode::PairingDeclined);
    let completed = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(completed.code(), ErrorCode::PairingDeclined);
}
