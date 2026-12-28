//! The pairing messages of RFC 0019 ("In the protocol") as bytes, numbered
//! by RFC 0007's rule. A certificate and a mailbox record travel as a byte
//! string that holds their canonical CBOR map, as `admit` carries an
//! admission; a request id is 16 bytes, and times are milliseconds since
//! the Unix epoch by the relay's clock.

use ncdb_core::cbor::Value;
use ncdb_core::ids::MemberId;

use super::{Fields, message};
use crate::store::pairing::RequestId;

/// A pairing request a member sends.
#[derive(Debug, PartialEq, Eq)]
pub enum PairingRequest {
    /// `mailbox {req, identity}`: the account's mailbox record.
    Mailbox {
        /// The request id.
        req: u64,
        /// The account's identity.
        identity: [u8; 32],
    },
    /// `follow-mailbox {req, certificate, mailbox record}`.
    FollowMailbox {
        /// The request id.
        req: u64,
        /// The member certificate's canonical map.
        certificate: Vec<u8>,
        /// The mailbox record's canonical map.
        record: Vec<u8>,
    },
    /// `unfollow-mailbox {req}`.
    UnfollowMailbox {
        /// The request id.
        req: u64,
    },
    /// `request-pairing {req, identity, sealed}`.
    RequestPairing {
        /// The request id.
        req: u64,
        /// The account's identity.
        identity: [u8; 32],
        /// The sealed request.
        sealed: Vec<u8>,
    },
    /// `wait-pairing {req, identity}`.
    WaitPairing {
        /// The request id.
        req: u64,
        /// The account's identity.
        identity: [u8; 32],
    },
    /// `answer-pairing {req, request id, sealed}`; no sealed bytes decline.
    AnswerPairing {
        /// The request id.
        req: u64,
        /// The pairing request it answers.
        id: RequestId,
        /// The sealed answer, or none for a decline.
        sealed: Option<Vec<u8>>,
    },
    /// `send-pairing {req, member id, sealed}`.
    SendPairing {
        /// The request id.
        req: u64,
        /// The waiting member.
        member: MemberId,
        /// The sealed answer.
        sealed: Vec<u8>,
    },
    /// `challenge-pairing {req, request id, positions}`: the two positions
    /// of the fingerprint words, different, from 1 to 32, increasing.
    ChallengePairing {
        /// The request id.
        req: u64,
        /// The pairing request it challenges.
        id: RequestId,
        /// The two positions.
        positions: [u8; 2],
    },
    /// `pairing-status {req, request id}`.
    PairingStatus {
        /// The request id.
        req: u64,
        /// The pairing request or wait asked about.
        id: RequestId,
    },
    /// `withdraw-pairing {req, request id}`.
    WithdrawPairing {
        /// The request id.
        req: u64,
        /// The pairing request or wait to withdraw.
        id: RequestId,
    },
}

impl PairingRequest {
    /// The request id.
    pub fn req(&self) -> u64 {
        match self {
            PairingRequest::Mailbox { req, .. }
            | PairingRequest::FollowMailbox { req, .. }
            | PairingRequest::UnfollowMailbox { req }
            | PairingRequest::RequestPairing { req, .. }
            | PairingRequest::WaitPairing { req, .. }
            | PairingRequest::AnswerPairing { req, .. }
            | PairingRequest::SendPairing { req, .. }
            | PairingRequest::ChallengePairing { req, .. }
            | PairingRequest::PairingStatus { req, .. }
            | PairingRequest::WithdrawPairing { req, .. } => *req,
        }
    }

    /// The type of the request, as its message names it.
    pub fn kind(&self) -> &'static str {
        match self {
            PairingRequest::Mailbox { .. } => "mailbox",
            PairingRequest::FollowMailbox { .. } => "follow-mailbox",
            PairingRequest::UnfollowMailbox { .. } => "unfollow-mailbox",
            PairingRequest::RequestPairing { .. } => "request-pairing",
            PairingRequest::WaitPairing { .. } => "wait-pairing",
            PairingRequest::AnswerPairing { .. } => "answer-pairing",
            PairingRequest::SendPairing { .. } => "send-pairing",
            PairingRequest::ChallengePairing { .. } => "challenge-pairing",
            PairingRequest::PairingStatus { .. } => "pairing-status",
            PairingRequest::WithdrawPairing { .. } => "withdraw-pairing",
        }
    }
}

/// The pairing request of this type, from its fields; none when the type
/// is not a pairing request, a field is missing or of the wrong shape, or
/// the request id is missing.
pub(super) fn read(kind: &str, req: Option<u64>, fields: &mut Fields) -> Option<PairingRequest> {
    let request = match kind {
        "mailbox" => PairingRequest::Mailbox {
            req: req?,
            identity: fields.array(3)?,
        },
        "follow-mailbox" => PairingRequest::FollowMailbox {
            req: req?,
            certificate: fields.bytes(3)?,
            record: fields.bytes(4)?,
        },
        "unfollow-mailbox" => PairingRequest::UnfollowMailbox { req: req? },
        "request-pairing" => PairingRequest::RequestPairing {
            req: req?,
            identity: fields.array(3)?,
            sealed: fields.bytes(4)?,
        },
        "wait-pairing" => PairingRequest::WaitPairing {
            req: req?,
            identity: fields.array(3)?,
        },
        "answer-pairing" => {
            let id = RequestId(fields.array(3)?);
            let sealed = match fields.take(4) {
                None => None,
                Some(Value::Bytes(sealed)) => Some(sealed),
                Some(_) => return None,
            };
            PairingRequest::AnswerPairing {
                req: req?,
                id,
                sealed,
            }
        }
        "send-pairing" => PairingRequest::SendPairing {
            req: req?,
            member: MemberId(fields.array(3)?),
            sealed: fields.bytes(4)?,
        },
        "challenge-pairing" => PairingRequest::ChallengePairing {
            req: req?,
            id: RequestId(fields.array(3)?),
            positions: read_positions(fields.take(4)?)?,
        },
        "pairing-status" => PairingRequest::PairingStatus {
            req: req?,
            id: RequestId(fields.array(3)?),
        },
        "withdraw-pairing" => PairingRequest::WithdrawPairing {
            req: req?,
            id: RequestId(fields.array(3)?),
        },
        _ => return None,
    };
    Some(request)
}

/// The positions of a challenge (RFC 0019, "In the protocol"): an array of
/// two unsigned integers, different, from 1 to 32, in increasing order (pm,
/// 2026-12-17, NOC-934); none for any other shape.
fn read_positions(value: Value) -> Option<[u8; 2]> {
    let Value::Array(items) = value else {
        return None;
    };
    let [Value::Unsigned(first), Value::Unsigned(second)] = items.as_slice() else {
        return None;
    };
    let in_range = |p: u64| (1..=32).contains(&p);
    (in_range(*first) && in_range(*second) && first < second)
        .then_some([*first as u8, *second as u8])
}

fn positions(positions: [u8; 2]) -> Value {
    Value::Array(positions.map(|p| Value::Unsigned(p.into())).to_vec())
}

/// Why a pairing request closed, as `pairing-closed` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// A device of the account answered it.
    Answered,
    /// A device of the account declined it.
    Declined,
    /// Its poster withdrew it.
    Withdrawn,
    /// It lapsed unanswered.
    Lapsed,
    /// Another device of the account challenged it: sent to the devices
    /// that did not.
    Challenged,
    /// Its member opened a new request, which took its place.
    Replaced,
}

impl Closed {
    /// The reason as the protocol writes it.
    pub fn reason(self) -> &'static str {
        match self {
            Closed::Answered => "answered",
            Closed::Declined => "declined",
            Closed::Withdrawn => "withdrawn",
            Closed::Lapsed => "lapsed",
            Closed::Challenged => "challenged",
            Closed::Replaced => "replaced",
        }
    }
}

fn id(id: RequestId) -> Value {
    Value::Bytes(id.0.to_vec())
}

/// `mailbox {req, identity, mailbox record}`.
pub fn mailbox(req: u64, identity: &[u8; 32], record: &[u8]) -> Vec<u8> {
    message(
        "mailbox",
        Some(req),
        vec![
            (3, Value::Bytes(identity.to_vec())),
            (4, Value::Bytes(record.to_vec())),
        ],
    )
}

/// `pairing-posted {req, request id, until, positions}`: the positions
/// only once a device of the account challenged the request.
pub fn pairing_posted(
    req: u64,
    request: RequestId,
    until: u64,
    challenge: Option<[u8; 2]>,
) -> Vec<u8> {
    let mut fields = vec![(3, id(request)), (4, Value::Unsigned(until))];
    if let Some(challenge) = challenge {
        fields.push((5, positions(challenge)));
    }
    message("pairing-posted", Some(req), fields)
}

/// `pairing-challenge {request id, positions}`, to each open connection of
/// the member that posted the request.
pub fn pairing_challenge(request: RequestId, challenge: [u8; 2]) -> Vec<u8> {
    message(
        "pairing-challenge",
        None,
        vec![(3, id(request)), (4, positions(challenge))],
    )
}

/// `pairing-request {request id, member id, posted at, until, sealed}`, to
/// a device that follows the mailbox.
pub fn pairing_request(
    request: RequestId,
    member: MemberId,
    posted_at: u64,
    until: u64,
    sealed: &[u8],
) -> Vec<u8> {
    message(
        "pairing-request",
        None,
        vec![
            (3, id(request)),
            (4, Value::Bytes(member.0.to_vec())),
            (5, Value::Unsigned(posted_at)),
            (6, Value::Unsigned(until)),
            (7, Value::Bytes(sealed.to_vec())),
        ],
    )
}

/// `pairing-answer {req, request id, sealed}`: without a request id when
/// sent live, without sealed bytes for a decline.
pub fn pairing_answer(req: Option<u64>, request: RequestId, sealed: Option<&[u8]>) -> Vec<u8> {
    let mut fields = vec![(3, id(request))];
    if let Some(sealed) = sealed {
        fields.push((4, Value::Bytes(sealed.to_vec())));
    }
    message("pairing-answer", req, fields)
}

/// `pairing-closed {request id, reason}`, to the devices that follow the
/// mailbox.
pub fn pairing_closed(request: RequestId, reason: Closed) -> Vec<u8> {
    message(
        "pairing-closed",
        None,
        vec![
            (3, id(request)),
            (4, Value::Text(reason.reason().to_owned())),
        ],
    )
}
