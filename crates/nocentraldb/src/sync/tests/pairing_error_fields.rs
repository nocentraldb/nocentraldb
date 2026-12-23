//! The fields a pairing error carries beside its code (Carsten,
//! 2026-12-23, NOC-1039 and NOC-1035; RFC 0019, "The challenge" and "In
//! the SDK"): a wrong typed word gives the first word that does not match
//! and the pairs of words still allowed.

use super::pairing_challenge::{asked, shown};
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
