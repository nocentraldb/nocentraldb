//! A pairing error's fields through the bridge's later events (Carsten,
//! 2026-12-23, NOC-1039 and NOC-1035): a wrong typed word's `position` and
//! `triesLeft`, and the `reason` of a `pairingExpired`, both for the new
//! device's request and for a request the laptop no longer lists.

use ncdb_core::cbor::Value;

use super::pairing_mailbox::{devices, later, later_result, listed, posted, runtime};
use super::{field, map, ok, text};
use crate::sync::tests::support::LocalRelay;

#[test]
fn a_wrong_word_s_position_and_tries_left_come_in_the_later_event() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, mut phone, identity) = devices(&runtime, &relay);
    let (mut on_laptop, mut on_phone) = (Vec::new(), Vec::new());
    posted(&mut phone, &identity, &mut on_phone);
    let shown = listed(&laptop, 1, &mut on_laptop).remove(0);
    let request = field(&shown, "request").unwrap().clone();
    let challenged = ok(
        &mut laptop,
        "account.challengePairing",
        map(&[("request", request.clone())]),
    );
    later(&laptop, &challenged, &mut on_laptop).unwrap();
    let wrong = Value::Array(vec![text("wrong"), text("words")]);
    let accepted = ok(
        &mut laptop,
        "account.acceptPairing",
        map(&[("request", request), ("answers", wrong)]),
    );
    let error = later_result(&laptop, &accepted, &mut on_laptop).unwrap_err();
    assert_eq!(field(&error, "code"), Some(&text("invalidValue")));
    assert_eq!(field(&error, "position"), Some(&Value::Unsigned(1)));
    assert_eq!(field(&error, "triesLeft"), Some(&Value::Unsigned(2)));
}

#[test]
fn a_withdrawn_request_s_reason_comes_in_the_later_events_of_both_devices() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, mut phone, identity) = devices(&runtime, &relay);
    let (mut on_laptop, mut on_phone) = (Vec::new(), Vec::new());
    let posted = posted(&mut phone, &identity, &mut on_phone);
    let handle = field(&posted, "request").unwrap().clone();
    let shown = listed(&laptop, 1, &mut on_laptop).remove(0);
    let request = field(&shown, "request").unwrap().clone();
    let withdrawn = ok(
        &mut phone,
        "account.withdrawPairing",
        map(&[("request", handle.clone())]),
    );
    assert_eq!(later(&phone, &withdrawn, &mut on_phone), Ok(Value::Null));

    // The new device's completion.
    let completed = ok(
        &mut phone,
        "account.pairingCompleted",
        map(&[("request", handle)]),
    );
    let error = later_result(&phone, &completed, &mut on_phone).unwrap_err();
    assert_eq!(field(&error, "code"), Some(&text("pairingExpired")));
    assert_eq!(field(&error, "reason"), Some(&text("withdrawn")));

    // The laptop no longer lists it, and gives the reason the relay sent.
    listed(&laptop, 0, &mut on_laptop);
    let challenged = ok(
        &mut laptop,
        "account.challengePairing",
        map(&[("request", request)]),
    );
    let error = later_result(&laptop, &challenged, &mut on_laptop).unwrap_err();
    assert_eq!(field(&error, "code"), Some(&text("pairingExpired")));
    assert_eq!(field(&error, "reason"), Some(&text("withdrawn")));
}
