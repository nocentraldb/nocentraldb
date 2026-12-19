//! The pairing messages of RFC 0019 ("In the protocol") on the member's
//! side: the requests a new device and a device of the account write, and
//! the relay's messages they read. A certificate and a mailbox record
//! travel as a byte string of their canonical map, a request id is 16
//! bytes, and times are milliseconds since the Unix epoch by the relay's
//! clock (NOC-730).

use std::collections::BTreeMap;

use ncdb_core::cbor::{Key, Value};

use super::{Answer, Unreadable, bytes, field, fixed, message, text, uint};

/// `mailbox {req, identity}`: asks for the account's mailbox record.
pub(crate) fn mailbox(req: u64, identity: &[u8; 32]) -> Vec<u8> {
    message("mailbox", Some(req), vec![Value::Bytes(identity.to_vec())])
}

/// `follow-mailbox {req, certificate, mailbox record}`.
pub(crate) fn follow_mailbox(req: u64, certificate: &[u8], record: &[u8]) -> Vec<u8> {
    message(
        "follow-mailbox",
        Some(req),
        vec![
            Value::Bytes(certificate.to_vec()),
            Value::Bytes(record.to_vec()),
        ],
    )
}

/// `unfollow-mailbox {req}`.
pub(crate) fn unfollow_mailbox(req: u64) -> Vec<u8> {
    message("unfollow-mailbox", Some(req), vec![])
}

/// `request-pairing {req, identity, sealed}`.
pub(crate) fn request_pairing(req: u64, identity: &[u8; 32], sealed: &[u8]) -> Vec<u8> {
    message(
        "request-pairing",
        Some(req),
        vec![
            Value::Bytes(identity.to_vec()),
            Value::Bytes(sealed.to_vec()),
        ],
    )
}

/// `wait-pairing {req, identity}`: the new device waits for an answer from
/// the account, after its invitation was scanned.
pub(crate) fn wait_pairing(req: u64, identity: &[u8; 32]) -> Vec<u8> {
    message(
        "wait-pairing",
        Some(req),
        vec![Value::Bytes(identity.to_vec())],
    )
}

/// `send-pairing {req, member id, sealed}`: the answer to the member that
/// waits, from a device that follows the mailbox.
pub(crate) fn send_pairing(req: u64, member: &[u8; 32], sealed: &[u8]) -> Vec<u8> {
    message(
        "send-pairing",
        Some(req),
        vec![Value::Bytes(member.to_vec()), Value::Bytes(sealed.to_vec())],
    )
}

/// `answer-pairing {req, request id, sealed}`; without sealed bytes, a
/// decline.
pub(crate) fn answer_pairing(req: u64, id: &[u8; 16], sealed: Option<&[u8]>) -> Vec<u8> {
    let mut fields = vec![Value::Bytes(id.to_vec())];
    if let Some(sealed) = sealed {
        fields.push(Value::Bytes(sealed.to_vec()));
    }
    message("answer-pairing", Some(req), fields)
}

/// `challenge-pairing {req, request id, positions}`: the two positions a
/// device of the account drew, as an array of two unsigned integers (pm,
/// 2026-12-17, NOC-934).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn challenge_pairing(req: u64, id: &[u8; 16], positions: [u8; 2]) -> Vec<u8> {
    message(
        "challenge-pairing",
        Some(req),
        vec![
            Value::Bytes(id.to_vec()),
            Value::Array(positions.map(|p| Value::Unsigned(p.into())).to_vec()),
        ],
    )
}

/// The positions of a challenge: two unsigned integers, different, from 1
/// to 32, in increasing order; anything else is unreadable.
fn positions(value: &Value) -> Result<[u8; 2], Unreadable> {
    let Value::Array(items) = value else {
        return Err(Unreadable);
    };
    let [first, second] = items.as_slice() else {
        return Err(Unreadable);
    };
    let (first, second) = (uint(first)?, uint(second)?);
    if first < 1 || second > 32 || first >= second {
        return Err(Unreadable);
    }
    Ok([first as u8, second as u8])
}

/// `pairing-status {req, request id}`.
pub(crate) fn pairing_status(req: u64, id: &[u8; 16]) -> Vec<u8> {
    message("pairing-status", Some(req), vec![Value::Bytes(id.to_vec())])
}

/// `withdraw-pairing {req, request id}`.
pub(crate) fn withdraw_pairing(req: u64, id: &[u8; 16]) -> Vec<u8> {
    message(
        "withdraw-pairing",
        Some(req),
        vec![Value::Bytes(id.to_vec())],
    )
}

/// Reads a pairing message of the relay of type `kind`; `None` when the
/// type is not one.
pub(super) fn decode(
    kind: &str,
    req: Option<u64>,
    m: &BTreeMap<Key, Value>,
) -> Option<Result<Answer, Unreadable>> {
    let read = || -> Result<Answer, Unreadable> {
        Ok(match kind {
            "mailbox" => Answer::Mailbox {
                req: req.ok_or(Unreadable)?,
                record: bytes(field(m, 4)?)?.to_vec(),
            },
            "pairing-posted" => Answer::PairingPosted {
                req: req.ok_or(Unreadable)?,
                id: fixed(field(m, 3)?)?,
                until: uint(field(m, 4)?)?,
                positions: match m.get(&Key::Unsigned(5)) {
                    Some(value) => Some(positions(value)?),
                    None => None,
                },
            },
            "pairing-challenge" => Answer::PairingChallenge {
                id: fixed(field(m, 3)?)?,
                positions: positions(field(m, 4)?)?,
            },
            "pairing-request" => Answer::PairingRequest {
                id: fixed(field(m, 3)?)?,
                member: fixed(field(m, 4)?)?,
                posted_at: uint(field(m, 5)?)?,
                until: uint(field(m, 6)?)?,
                sealed: bytes(field(m, 7)?)?.to_vec(),
            },
            "pairing-answer" => Answer::PairingReply {
                req,
                id: fixed(field(m, 3)?)?,
                sealed: match m.get(&Key::Unsigned(4)) {
                    Some(sealed) => Some(bytes(sealed)?.to_vec()),
                    None => None,
                },
            },
            _ => Answer::PairingClosed {
                id: fixed(field(m, 3)?)?,
                reason: text(field(m, 4)?)?.to_owned(),
            },
        })
    };
    match kind {
        "mailbox" | "pairing-posted" | "pairing-challenge" | "pairing-request"
        | "pairing-answer" | "pairing-closed" => Some(read()),
        _ => None,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "pairing_tests.rs"]
mod tests;
