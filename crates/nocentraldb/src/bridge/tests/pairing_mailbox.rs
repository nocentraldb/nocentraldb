//! Pairing without a scan through the bridge (RFC 0019, "In the SDK";
//! NOC-732). A call that waits for the relay would hold back every call
//! after it, so each such call answers `{"later": n}` at once, and its
//! result follows as the event `{"event": "later", "later": n, "ok":
//! value}` or `{"event": "later", "later": n, "error": {"code", "message"}}`:
//! `account.requestPairing`, `account.pairingCompleted`,
//! `account.withdrawPairing`, `account.acceptPairing`,
//! `account.declinePairing`, and the one-scan way's
//! `account.waitForPairing` and `account.pairThroughRelay` (NOC-733).
//! `account.followPairingRequests` answers the
//! open requests and from then on a `pairingRequests` event whenever they
//! change, until `account.unfollowPairingRequests`.

use std::time::{Duration, Instant};

use ncdb_core::cbor::{self, Value};

use super::{Bridge, LOCK, as_text, field, map, ok, text};
use crate::sync::tests::support::{self, LocalRelay};

/// The laptop, the account's first device.
const LAPTOP: support::Who = 1;

/// Every event of `bridge` taken now.
pub(super) fn events(bridge: &Bridge) -> Vec<Value> {
    bridge
        .events()
        .expect("an open database")
        .take()
        .iter()
        .map(|bytes| cbor::decode(bytes).unwrap())
        .collect()
}

/// The result of the later call `answer` started: its `ok` value, or its
/// error code.
pub(super) fn later(
    bridge: &Bridge,
    answer: &Value,
    seen: &mut Vec<Value>,
) -> Result<Value, String> {
    later_result(bridge, answer, seen)
        .map_err(|error| as_text(field(&error, "code").unwrap()).to_owned())
}

/// The result of the later call `answer` started: its `ok` value, or its
/// whole error map.
pub(super) fn later_result(
    bridge: &Bridge,
    answer: &Value,
    seen: &mut Vec<Value>,
) -> Result<Value, Value> {
    let n = field(answer, "later").expect("a later call").clone();
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "no result in time"
        );
        seen.extend(events(bridge));
        let found = seen.iter().position(|event| {
            field(event, "event") == Some(&text("later")) && field(event, "later") == Some(&n)
        });
        if let Some(at) = found {
            let event = seen.remove(at);
            return match (field(&event, "ok"), field(&event, "error")) {
                (Some(ok), None) => Ok(ok.clone()),
                (None, Some(error)) => Err(error.clone()),
                other => panic!("a later event of neither kind: {other:?}"),
            };
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The open requests of the newest `pairingRequests` event once it lists
/// `count`.
pub(super) fn listed(bridge: &Bridge, count: usize, seen: &mut Vec<Value>) -> Vec<Value> {
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "not listed in time"
        );
        seen.extend(events(bridge));
        let newest = seen
            .iter()
            .rev()
            .find(|event| field(event, "event") == Some(&text("pairingRequests")));
        if let Some(Value::Array(requests)) = newest.and_then(|event| field(event, "requests"))
            && requests.len() == count
        {
            return requests.clone();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn words(value: &Value) -> Vec<String> {
    match field(value, "fingerprintWords") {
        Some(Value::Array(words)) => words.iter().map(|w| as_text(w).to_owned()).collect(),
        other => panic!("words: {other:?}"),
    }
}

/// A laptop of the account through the bridge, which follows its mailbox,
/// and a phone waiting to be paired through another.
pub(super) fn devices(
    runtime: &tokio::runtime::Runtime,
    relay: &LocalRelay,
) -> (Bridge, Bridge, String) {
    let db = runtime.block_on(support::open(LAPTOP, &relay.url()));
    support::now(db.spaces().create()).unwrap();
    runtime.block_on(support::synced(&db));
    let identity = db.account().identity().unwrap();
    let mut laptop = Bridge::new();
    laptop.adopt(db, super::super::asks::Asks::default());
    let followed = ok(&mut laptop, "account.followPairingRequests", map(&[]));
    assert_eq!(followed, Value::Array(vec![]));
    let mut phone = Bridge::new();
    ok(
        &mut phone,
        "open",
        map(&[
            ("lock", text(LOCK)),
            ("inMemory", Value::Bool(true)),
            ("relay", text(&relay.url())),
            ("pairing", Value::Bool(true)),
        ]),
    );
    (laptop, phone, identity)
}

/// The phone's request, posted once the laptop follows the mailbox.
pub(super) fn posted(phone: &mut Bridge, identity: &str, seen: &mut Vec<Value>) -> Value {
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "no mailbox in time"
        );
        let answer = ok(
            phone,
            "account.requestPairing",
            map(&[("identity", text(identity))]),
        );
        match later(phone, &answer, seen) {
            Ok(request) => return request,
            Err(code) if code == "unknownMailbox" => std::thread::sleep(Duration::from_millis(20)),
            Err(code) => panic!("{code}"),
        }
    }
}

pub(super) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

#[test]
fn a_phone_pairs_through_the_bridge_once_two_of_its_words_are_typed() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, mut phone, identity) = devices(&runtime, &relay);
    let (mut on_laptop, mut on_phone) = (Vec::new(), Vec::new());
    let request = posted(&mut phone, &identity, &mut on_phone);
    assert!(matches!(field(&request, "until"), Some(Value::Unsigned(_))));
    assert_eq!(field(&request, "fingerprint"), None, "no fingerprint");
    assert_eq!(field(&request, "fingerprintWords"), None);
    let invitation = ok(&mut phone, "invitation", map(&[]));
    let handle = field(&request, "request").unwrap().clone();
    let completed = ok(
        &mut phone,
        "account.pairingCompleted",
        map(&[("request", handle.clone())]),
    );
    let challenged = ok(
        &mut phone,
        "account.pairingChallenged",
        map(&[("request", handle)]),
    );

    let shown = listed(&laptop, 1, &mut on_laptop);
    assert_eq!(field(&shown[0], "kind"), Some(&text("device")));
    assert_eq!(
        field(&shown[0], "member"),
        field(&invitation, "member"),
        "the phone's own member id"
    );
    assert_eq!(field(&shown[0], "fingerprint"), None, "no fingerprint");
    assert_eq!(field(&shown[0], "fingerprintWords"), None);
    assert!(matches!(
        field(&shown[0], "postedAt"),
        Some(Value::Unsigned(_))
    ));
    let id = field(&shown[0], "request").unwrap().clone();
    let drawn = ok(
        &mut laptop,
        "account.challengePairing",
        map(&[("request", id.clone())]),
    );
    let drawn = later(&laptop, &drawn, &mut on_laptop).unwrap();
    let challenged = later(&phone, &challenged, &mut on_phone).unwrap();
    assert_eq!(field(&challenged, "positions"), field(&drawn, "positions"));
    let all = words(&invitation);
    let Some(Value::Array(positions)) = field(&drawn, "positions") else {
        panic!("positions");
    };
    let shown_words: Vec<String> = positions
        .iter()
        .map(|p| match p {
            Value::Unsigned(p) => all[*p as usize - 1].clone(),
            _ => panic!("a position"),
        })
        .collect();
    assert_eq!(
        field(&challenged, "words"),
        Some(&Value::Array(shown_words.iter().map(|w| text(w)).collect()))
    );
    let answers = |first: &str, second: &str| Value::Array(vec![text(first), text(second)]);
    let wrong = ok(
        &mut laptop,
        "account.acceptPairing",
        map(&[
            ("request", id.clone()),
            ("answers", answers("wrong", &shown_words[1])),
        ]),
    );
    assert_eq!(
        later(&laptop, &wrong, &mut on_laptop).unwrap_err(),
        "invalidValue"
    );
    let accepted = ok(
        &mut laptop,
        "account.acceptPairing",
        map(&[
            ("request", id),
            (
                "answers",
                answers(&shown_words[0].to_uppercase(), &shown_words[1]),
            ),
        ]),
    );
    let accepted = later(&laptop, &accepted, &mut on_laptop).unwrap();
    assert!(matches!(field(&accepted, "added"), Some(Value::Array(added)) if added.len() == 1));
    assert_eq!(field(&accepted, "askAdmins"), Some(&Value::Array(vec![])));

    let completed = later(&phone, &completed, &mut on_phone).unwrap();
    assert_eq!(field(&completed, "identity"), Some(&text(&identity)));
    assert_eq!(field(&completed, "origin"), Some(&text("paired")));
    listed(&laptop, 0, &mut on_laptop);
    ok(&mut laptop, "account.unfollowPairingRequests", map(&[]));
}

#[test]
fn a_declined_request_fails_its_completion_with_pairing_declined() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, mut phone, identity) = devices(&runtime, &relay);
    let (mut on_laptop, mut on_phone) = (Vec::new(), Vec::new());
    let request = posted(&mut phone, &identity, &mut on_phone);
    let handle = field(&request, "request").unwrap().clone();
    let completed = ok(
        &mut phone,
        "account.pairingCompleted",
        map(&[("request", handle)]),
    );
    let shown = listed(&laptop, 1, &mut on_laptop);
    let declined = ok(
        &mut laptop,
        "account.declinePairing",
        map(&[("request", field(&shown[0], "request").unwrap().clone())]),
    );
    assert_eq!(later(&laptop, &declined, &mut on_laptop), Ok(Value::Null));
    assert_eq!(
        later(&phone, &completed, &mut on_phone).unwrap_err(),
        "pairingDeclined"
    );
}

#[test]
fn a_withdrawn_request_leaves_the_laptops_list() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (laptop, mut phone, identity) = devices(&runtime, &relay);
    let (mut on_laptop, mut on_phone) = (Vec::new(), Vec::new());
    let request = posted(&mut phone, &identity, &mut on_phone);
    listed(&laptop, 1, &mut on_laptop);
    let withdrawn = ok(
        &mut phone,
        "account.withdrawPairing",
        map(&[("request", field(&request, "request").unwrap().clone())]),
    );
    assert_eq!(later(&phone, &withdrawn, &mut on_phone), Ok(Value::Null));
    listed(&laptop, 0, &mut on_laptop);
}

#[test]
fn an_identity_that_is_not_hex_is_invalid_value() {
    let mut phone = Bridge::new();
    ok(
        &mut phone,
        "open",
        map(&[
            ("lock", text(LOCK)),
            ("inMemory", Value::Bool(true)),
            ("relay", text("ws://127.0.0.1:9")),
            ("pairing", Value::Bool(true)),
        ]),
    );
    let answer = ok(
        &mut phone,
        "account.requestPairing",
        map(&[("identity", text("not hex"))]),
    );
    assert_eq!(
        later(&phone, &answer, &mut Vec::new()).unwrap_err(),
        "invalidValue"
    );
}

#[test]
fn a_phone_pairs_through_the_bridge_with_one_scan() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (mut laptop, mut phone, identity) = devices(&runtime, &relay);
    ok(&mut laptop, "account.unfollowPairingRequests", map(&[]));
    let (mut on_laptop, mut on_phone) = (Vec::new(), Vec::new());
    let waiting = ok(
        &mut phone,
        "account.waitForPairing",
        map(&[("identity", text(&identity))]),
    );
    let wait = later(&phone, &waiting, &mut on_phone).unwrap();
    assert!(matches!(field(&wait, "until"), Some(Value::Unsigned(_))));
    let completed = ok(
        &mut phone,
        "account.pairingCompleted",
        map(&[("request", field(&wait, "request").unwrap().clone())]),
    );
    let invitation = ok(&mut phone, "invitation", map(&[]));
    let scanned = field(&invitation, "text").unwrap().clone();

    let sent = ok(
        &mut laptop,
        "account.pairThroughRelay",
        map(&[("kind", text("device")), ("invitation", scanned.clone())]),
    );
    let sent = later(&laptop, &sent, &mut on_laptop).unwrap();
    assert!(matches!(field(&sent, "added"), Some(Value::Array(added)) if added.len() == 1));
    assert_eq!(field(&sent, "askAdmins"), Some(&Value::Array(vec![])));
    let completed = later(&phone, &completed, &mut on_phone).unwrap();
    assert_eq!(field(&completed, "identity"), Some(&text(&identity)));
    assert_eq!(field(&completed, "origin"), Some(&text("paired")));

    let again = ok(
        &mut laptop,
        "account.pairThroughRelay",
        map(&[("kind", text("device")), ("invitation", scanned)]),
    );
    assert!(later(&laptop, &again, &mut on_laptop).is_err());
}

#[test]
fn a_withdrawn_wait_fails_its_completion_with_pairing_expired() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (_laptop, mut phone, identity) = devices(&runtime, &relay);
    let mut on_phone = Vec::new();
    let waiting = ok(
        &mut phone,
        "account.waitForPairing",
        map(&[("identity", text(&identity))]),
    );
    let wait = later(&phone, &waiting, &mut on_phone).unwrap();
    let handle = field(&wait, "request").unwrap().clone();
    let completed = ok(
        &mut phone,
        "account.pairingCompleted",
        map(&[("request", handle.clone())]),
    );
    let withdrawn = ok(
        &mut phone,
        "account.withdrawPairing",
        map(&[("request", handle)]),
    );
    assert_eq!(later(&phone, &withdrawn, &mut on_phone), Ok(Value::Null));
    assert_eq!(
        later(&phone, &completed, &mut on_phone).unwrap_err(),
        "pairingExpired"
    );
}

// NOC-1076: a tab that takes the database over runs a new core, and the
// SDK may still send it a call with the handle of a request the old core
// posted. Each core numbers its requests from a start of its own, so every
// call that takes a request handle refuses that handle and acts on no
// request of the new core.
#[test]
fn a_request_handle_of_another_core_is_refused_by_every_call_that_takes_one() {
    let runtime = runtime();
    let relay = runtime.block_on(LocalRelay::server(None));
    let (laptop, mut old, identity) = devices(&runtime, &relay);
    let (mut on_laptop, mut on_old, mut on_next) = (Vec::new(), Vec::new(), Vec::new());
    let kept = field(&posted(&mut old, &identity, &mut on_old), "request")
        .unwrap()
        .clone();
    let mut next = Bridge::new();
    ok(
        &mut next,
        "open",
        map(&[
            ("lock", text(LOCK)),
            ("inMemory", Value::Bool(true)),
            ("relay", text(&relay.url())),
            ("pairing", Value::Bool(true)),
        ]),
    );
    let fresh = field(&posted(&mut next, &identity, &mut on_next), "request")
        .unwrap()
        .clone();
    assert_ne!(fresh, kept);
    listed(&laptop, 2, &mut on_laptop);
    for call in [
        "account.pairingChallenged",
        "account.pairingCompleted",
        "account.withdrawPairing",
    ] {
        let answer = super::send(&mut next, 9, call, map(&[("request", kept.clone())]));
        assert!(
            field(&answer, "error").is_some(),
            "{call} took the handle: {answer:?}"
        );
    }
    // The next core's own request is still open, at the relay too.
    listed(&laptop, 2, &mut on_laptop);
    let withdrawn = ok(
        &mut next,
        "account.withdrawPairing",
        map(&[("request", fresh)]),
    );
    assert_eq!(later(&next, &withdrawn, &mut on_next), Ok(Value::Null));
    listed(&laptop, 1, &mut on_laptop);
}
