//! A fingerprint's words through the bridge (RFC 0019, "Where it shows";
//! NOC-729): `invitation` answers `fingerprintWords` beside `fingerprint`,
//! and `account.pairingFingerprintWords` gives the words of an invitation
//! that `account.pairingFingerprint` gives as digits, both as 32 texts. The
//! shared vectors of docs/rfc/vectors/0019 pin them; the TypeScript SDK
//! checks the same files.

use ncdb_core::cbor::Value;

use super::{Bridge, LOCK, as_text, code, field, map, ok, opened, send, text};

const VECTORS: &str = "../../docs/rfc/vectors";

/// The line of `file` under docs/rfc/vectors that starts with `name: `.
fn line(file: &str, name: &str) -> String {
    let path = format!("{}/{VECTORS}/{file}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{path}: {error}"))
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}: ")).map(str::to_owned))
        .unwrap_or_else(|| panic!("{file} has no {name}"))
}

/// `value` as words, when it is an array of 32 texts.
fn words(value: &Value) -> String {
    match value {
        Value::Array(words) if words.len() == 32 => {
            words.iter().map(as_text).collect::<Vec<_>>().join(" ")
        }
        other => panic!("not 32 words: {other:?}"),
    }
}

/// `account.pairingFingerprintWords` of `invitation` on `bridge`'s database.
fn pairing_words(bridge: &mut Bridge, invitation: Value) -> String {
    words(&ok(
        bridge,
        "account.pairingFingerprintWords",
        map(&[("invitation", invitation)]),
    ))
}

#[test]
fn the_pairing_words_of_the_shared_vectors_are_the_ones_they_give() {
    let mut laptop = opened();
    for name in ["invitation-pairing", "invitation", "invitation-statement"] {
        let path = format!("{}/{VECTORS}/0003/{name}.txt", env!("CARGO_MANIFEST_DIR"));
        let invitation = std::fs::read_to_string(path).unwrap();
        assert_eq!(
            pairing_words(&mut laptop, text(invitation.trim())),
            line("0019/fingerprint-words.txt", name),
            "{name}"
        );
    }
}

#[test]
fn a_waiting_database_shows_the_words_the_device_that_pairs_it_reads() {
    let mut laptop = opened();
    let mut phone = Bridge::new();
    let args = [
        ("lock", text(LOCK)),
        ("inMemory", Value::Bool(true)),
        ("pairing", Value::Bool(true)),
    ];
    send(&mut phone, 1, "open", map(&args));
    let own = ok(&mut phone, "invitation", map(&[]));
    let shown = words(field(&own, "fingerprintWords").expect("fingerprintWords"));
    let invitation = field(&own, "text").expect("a text").clone();
    assert_eq!(pairing_words(&mut laptop, invitation), shown);
    let laptops = ok(&mut laptop, "invitation", map(&[]));
    assert_ne!(
        words(field(&laptops, "fingerprintWords").expect("fingerprintWords")),
        shown,
        "not the laptop's account"
    );
}

#[test]
fn a_text_that_is_no_invitation_has_no_pairing_words() {
    let mut laptop = opened();
    assert_eq!(
        code(
            &mut laptop,
            "account.pairingFingerprintWords",
            map(&[("invitation", text("ncdb-invite-1:AAAA"))])
        ),
        "invalidValue"
    );
}
