//! The fields a pairing error carries beside its code (Carsten,
//! 2026-12-23, NOC-1039 and NOC-1035; RFC 0019, "The challenge" and "In
//! the SDK"): a wrong typed word gives the first word that does not match
//! and the pairs of words still allowed, and every `PairingExpired` gives
//! why the request is no longer open. The reasons the other tests cover:
//! "lapsed" in pairing_mailbox_lapse.rs, "notWaiting" and a withdrawn wait
//! in pairing_one_scan.rs, and "answered" for a request this device
//! declined in pairing_mailbox.rs.

use std::time::Duration;

use super::pairing_challenge::{asked, posted, requests, shown, waiting};
use super::support::*;
use crate::error::ErrorCode;

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_word_carries_the_first_word_that_does_not_match_and_the_tries_left() {
    let relay = LocalRelay::server(None).await;
    let (_laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    chosen.challenge().await.unwrap();
    let [a, b] = shown(&request).await;

    let wrong = chosen.accept(["wrong", "wrong"]).await.unwrap_err();
    assert_eq!(wrong.code(), ErrorCode::InvalidValue);
    assert_eq!((wrong.position(), wrong.tries_left()), (Some(1), Some(2)));
    let wrong = chosen.accept([a, "wrong"]).await.unwrap_err();
    assert_eq!((wrong.position(), wrong.tries_left()), (Some(2), Some(1)));

    // The third wrong pair declines the request: no longer a word to fix.
    let third = chosen.accept(["wrong", b]).await.unwrap_err();
    assert_eq!(third.code(), ErrorCode::PairingDeclined);
    assert_eq!((third.position(), third.tries_left()), (None, None));
}

#[test]
fn an_error_of_another_kind_carries_neither_field() {
    let error = crate::error::Error::new(ErrorCode::InvalidValue, "another value");
    assert_eq!((error.position(), error.tries_left()), (None, None));
}

/// The `PairingExpired` of `error`, with its reason.
fn expired(error: crate::error::Error) -> Option<&'static str> {
    assert_eq!(error.code(), ErrorCode::PairingExpired, "{error:?}");
    error.reason()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_withdrawn_request_is_withdrawn_on_the_new_device_and_on_the_account_s() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    request.withdraw().await.unwrap();
    let failed = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(expired(failed), Some("withdrawn"));
    eventually("the laptop no longer shows it", || {
        laptop
            .account()
            .pairing_requests()
            .unwrap()
            .current()
            .is_empty()
    })
    .await;
    assert_eq!(
        expired(chosen.challenge().await.unwrap_err()),
        Some("withdrawn")
    );
    assert_eq!(
        expired(chosen.decline().await.unwrap_err()),
        Some("withdrawn")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_withdrawn_after_challenge_is_withdrawn_on_accept() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _phone, request, chosen, _followed) = asked(&relay).await;
    chosen.challenge().await.unwrap();
    let [a, b] = shown(&request).await;
    request.withdraw().await.unwrap();
    eventually("the laptop no longer shows it", || {
        laptop
            .account()
            .pairing_requests()
            .unwrap()
            .current()
            .is_empty()
    })
    .await;
    assert_eq!(
        expired(chosen.accept([a, b]).await.unwrap_err()),
        Some("withdrawn")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_another_device_declined_or_challenged_is_answered_for_this_one() {
    let relay = LocalRelay::server(None).await;
    let (laptop, phone, request, chosen, _followed) = asked(&relay).await;
    let identity = laptop.account().identity().unwrap();
    let desktop = open(2, &relay.url()).await;
    let mut on_desktop = desktop.account().pairing_requests().unwrap().subscribe();
    let theirs = requests(&mut on_desktop, 1).await.remove(0);
    // The laptop challenges it: the desktop sees it closed, "challenged".
    chosen.challenge().await.unwrap();
    requests(&mut on_desktop, 0).await;
    assert_eq!(
        expired(theirs.challenge().await.unwrap_err()),
        Some("answered")
    );

    // A second request, once the phone learned the first was declined;
    // the laptop declines it.
    chosen.decline().await.unwrap();
    let declined = tokio::time::timeout(Duration::from_secs(10), request.completed())
        .await
        .expect("in time")
        .unwrap_err();
    assert_eq!(declined.code(), ErrorCode::PairingDeclined);
    let mut on_laptop = laptop.account().pairing_requests().unwrap().subscribe();
    let _second = posted(&phone, &identity).await;
    let theirs = requests(&mut on_desktop, 1).await.remove(0);
    requests(&mut on_laptop, 1)
        .await
        .remove(0)
        .decline()
        .await
        .unwrap();
    requests(&mut on_desktop, 0).await;
    assert_eq!(
        expired(theirs.challenge().await.unwrap_err()),
        Some("answered")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_whose_end_this_device_does_not_know_is_lapsed() {
    let relay = LocalRelay::server(None).await;
    let (laptop, _phone, _request, chosen, followed) = asked(&relay).await;
    // The laptop stops following: it forgets the requests it was shown.
    drop(followed);
    eventually("the laptop no longer follows", || {
        laptop
            .lock()
            .sync
            .as_ref()
            .is_some_and(|sync| sync.mailbox.incoming.is_empty())
    })
    .await;
    assert_eq!(
        expired(chosen.challenge().await.unwrap_err()),
        Some("lapsed")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn challenged_after_the_request_was_answered_is_answered() {
    let relay = LocalRelay::server(None).await;
    let laptop = open(1, &relay.url()).await;
    now(laptop.spaces().create()).unwrap();
    synced(&laptop).await;
    let identity = laptop.account().identity().unwrap();
    let _followed = laptop.account().pairing_requests().unwrap().subscribe();
    let phone = waiting(&relay.url()).await;
    let request = posted(&phone, &identity).await;
    // As when the answer came before this device learned the positions.
    phone.lock().answer_own_pairing_request();
    assert_eq!(
        expired(request.challenged().await.unwrap_err()),
        Some("answered")
    );
}

#[test]
fn an_error_of_another_kind_has_no_reason() {
    let error = crate::error::Error::new(ErrorCode::NotAllowed, "not allowed");
    assert_eq!(error.reason(), None);
}
