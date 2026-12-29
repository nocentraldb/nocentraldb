//! The member's side of RFC 0007's messages ("The keys of each message"):
//! the requests the SDK writes and the answers it reads, each one CBOR map
//! with the type at key 1, the request id at key 2 when it has one, then
//! its fields at keys 3, 4, ... in the RFC's order.

use std::collections::BTreeMap;

use ncdb_core::cbor::{self, Key, Value};
use ncdb_core::ids::SpaceId;

mod files;
pub(crate) mod pairing;
mod person_keys;

#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use files::{file_commit, file_copy, file_fetch, file_upload};
use person_keys::record;
pub(crate) use person_keys::{Record, person_keys, put_person_keys};

/// The protocol versions the SDK speaks.
pub(crate) const VERSIONS: [u64; 1] = [1];

/// The largest message, in bytes (RFC 0007, "Transport and encoding",
/// **Limits that hold on every backend.**).
pub(crate) const MAX_MESSAGE: usize = 23 * 1024;

/// The longest text that carries a message: [`MAX_MESSAGE`] bytes as
/// base64 (RFC 0007, "Transport and encoding"; NOC-338).
pub(crate) const MAX_TEXT: usize = MAX_MESSAGE.div_ceil(3) * 4;

/// The text frame that carries the message `bytes`: its standard base64,
/// with padding. API Gateway's WebSocket APIs close a connection that
/// sends a binary frame, so every member sends text to every relay
/// (Carsten, 2026-11-15, NOC-338, option A).
pub(crate) fn to_text(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The message a frame from the relay carries: the base64 of its text,
/// whichever frame type brought it, or `None` when it is no standard
/// base64 or longer than [`MAX_TEXT`]. AWS documents no frame type for
/// what API Gateway delivers of a relay's post, so a binary frame that
/// holds the text is read too.
pub(crate) fn from_text(text: &[u8]) -> Option<Vec<u8>> {
    use base64::Engine;
    if text.len() > MAX_TEXT {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(text).ok()
}

/// The most frames one push carries (RFC 0007, "Transport and encoding",
/// **Limits that hold on every backend.**).
pub(crate) const MAX_PUSH: usize = 32;

/// What a message holds besides its frames: the type, the request id, the
/// space id and CBOR's own bytes, with room to spare.
const OVERHEAD: usize = 1024;

/// The error codes RFC 0007 lists ("The errors").
const CODES: [&str; 26] = [
    "unsupported_version",
    "unauthenticated",
    "not_member",
    "removed_member",
    "unknown_space",
    "space_exists",
    "not_allowed",
    "malformed",
    "too_large",
    "unsupported_suite",
    "bad_signature",
    "author_not_member",
    "membership_rule",
    "too_early",
    "epoch_changed",
    "bad_record",
    "compacted",
    "bad_cursor",
    "rate_limited",
    "unavailable",
    "file_missing",
    "file_too_large",
    "file_mismatch",
    "file_quota",
    // RFC 0019, "In the protocol".
    "unknown_mailbox",
    "unknown_request",
];

/// What the SDK keeps of a code the relay sent that RFC 0007 does not
/// list (NOC-146).
const UNKNOWN_ERROR: &str = "unknown_error";

/// What the SDK keeps of `code`, which the relay sent: the code itself
/// when RFC 0007 lists it, else [`UNKNOWN_ERROR`], so the relay's own text
/// never reaches the app. The one mapping for every code the relay sends:
/// the sync status shows it (NOC-146), and the log records a refusal of a
/// change by it (NOC-188).
pub(crate) fn mapped_code(code: &str) -> String {
    let shown = if CODES.contains(&code) {
        code
    } else {
        UNKNOWN_ERROR
    };
    shown.to_owned()
}

/// The client string `hello` carries (RFC 0007, "Opening a connection").
const CLIENT: &str = concat!("ncdb-rs/", env!("CARGO_PKG_VERSION"));

fn message(kind: &str, req: Option<u64>, fields: Vec<Value>) -> Vec<u8> {
    let mut map = BTreeMap::new();
    map.insert(Key::Unsigned(1), Value::Text(kind.to_owned()));
    if let Some(req) = req {
        map.insert(Key::Unsigned(2), Value::Unsigned(req));
    }
    for (key, value) in (3..).zip(fields) {
        map.insert(Key::Unsigned(key), value);
    }
    cbor::encode(&Value::Map(map))
}

pub(crate) fn hello() -> Vec<u8> {
    let versions = VERSIONS.iter().map(|v| Value::Unsigned(*v)).collect();
    message(
        "hello",
        None,
        vec![Value::Array(versions), Value::Text(CLIENT.to_owned())],
    )
}

/// The context string in front of the relay id and the nonce of what a
/// member signs to authenticate a connection (RFC 0007, "Opening a
/// connection"). The relay's own copy is `ncdb_relay::auth::CONTEXT`; a
/// native test pins the two digests equal.
const AUTH_CONTEXT: &[u8] = b"nocentraldb/relay-auth";

/// What the member signs to authenticate a connection: SHA-256 of the
/// context, the relay id and the relay's nonce.
pub(crate) fn auth_digest(relay_id: &[u8], nonce: &[u8; 32]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(AUTH_CONTEXT);
    hash.update(relay_id);
    hash.update(nonce);
    hash.finalize().into()
}

pub(crate) fn auth(signing: [u8; 32], agreement: [u8; 32], signature: [u8; 64]) -> Vec<u8> {
    message(
        "auth",
        None,
        vec![
            Value::Bytes(signing.to_vec()),
            Value::Bytes(agreement.to_vec()),
            Value::Bytes(signature.to_vec()),
        ],
    )
}

pub(crate) fn push(req: u64, space: SpaceId, frames: &[Vec<u8>]) -> Vec<u8> {
    let frames = frames.iter().map(|f| Value::Bytes(f.clone())).collect();
    message(
        "push",
        Some(req),
        vec![Value::Bytes(space.0.to_vec()), Value::Array(frames)],
    )
}

/// `push` of one frame that went up through the upload `id` (RFC 0007,
/// "Large changes"): its element is `{1: upload id}`.
pub(crate) fn push_upload(req: u64, space: SpaceId, id: &[u8]) -> Vec<u8> {
    let reference = Value::Map(BTreeMap::from([(
        Key::Unsigned(1),
        Value::Bytes(id.to_vec()),
    )]));
    message(
        "push",
        Some(req),
        vec![
            Value::Bytes(space.0.to_vec()),
            Value::Array(vec![reference]),
        ],
    )
}

/// `upload {req, space, size}`: an upload URL for a frame of `size` bytes.
pub(crate) fn upload(req: u64, space: SpaceId, size: usize) -> Vec<u8> {
    message(
        "upload",
        Some(req),
        vec![Value::Bytes(space.0.to_vec()), Value::Unsigned(size as u64)],
    )
}

/// Whether `frame` fits into a push of its own; a larger one goes up
/// through an upload.
pub(crate) fn fits_a_push(frame: &[u8]) -> bool {
    frame.len() + 16 <= MAX_MESSAGE - OVERHEAD
}

pub(crate) fn pull(req: u64, space: SpaceId, epoch: [u8; 16], after: u64) -> Vec<u8> {
    message(
        "pull",
        Some(req),
        vec![
            Value::Bytes(space.0.to_vec()),
            Value::Bytes(epoch.to_vec()),
            Value::Unsigned(after),
            Value::Unsigned(256),
        ],
    )
}

pub(crate) fn subscribe(req: u64, space: SpaceId, epoch: [u8; 16], after: u64) -> Vec<u8> {
    message(
        "subscribe",
        Some(req),
        vec![
            Value::Bytes(space.0.to_vec()),
            Value::Bytes(epoch.to_vec()),
            Value::Unsigned(after),
        ],
    )
}

/// `keys {req, space, epoch, after}`: one page of the space's control
/// changes after `after` (RFC 0007, "Keys and the person-key store").
pub(crate) fn keys(req: u64, space: SpaceId, epoch: [u8; 16], after: u64) -> Vec<u8> {
    message(
        "keys",
        Some(req),
        vec![
            Value::Bytes(space.0.to_vec()),
            Value::Bytes(epoch.to_vec()),
            Value::Unsigned(after),
        ],
    )
}

/// `admit` {2 req, 3 admission}: an admission's canonical map (RFC 0007,
/// "Admit: present an admission token").
pub(crate) fn admit(req: u64, admission: Vec<u8>) -> Vec<u8> {
    message("admit", Some(req), vec![Value::Bytes(admission)])
}

pub(crate) fn ping(req: u64) -> Vec<u8> {
    message("ping", Some(req), Vec::new())
}

/// The frames of `frames`, in order, in groups that each fit into one
/// push: at most [`MAX_PUSH`] frames, and at most [`MAX_MESSAGE`] bytes. A
/// frame too large for any push goes alone, and goes up through an upload
/// (RFC 0007, "Large changes").
pub(crate) fn batches(frames: Vec<Vec<u8>>) -> Vec<Vec<Vec<u8>>> {
    let mut batches: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut size = 0;
    for frame in frames {
        let fits = batches.last().is_some_and(|batch| {
            batch.len() < MAX_PUSH && size + frame.len() + 16 <= MAX_MESSAGE - OVERHEAD
        });
        if fits {
            size += frame.len() + 16;
            batches.last_mut().expect("a batch").push(frame);
        } else {
            size = frame.len() + 16;
            batches.push(vec![frame]);
        }
    }
    batches
}

/// One entry of a space's log, with its frame.
pub(crate) struct Entry {
    pub(crate) position: u64,
    pub(crate) frame: Vec<u8>,
}

/// One entry of a space's log as `entries` carries it: its frame, or a
/// short-lived URL that serves it (RFC 0007, "Large changes").
pub(crate) struct Listed {
    pub(crate) position: u64,
    pub(crate) carried: Carried,
}

/// How an entry carries its frame.
pub(crate) enum Carried {
    Frame(Vec<u8>),
    Download { url: String, size: u64 },
}

/// The result of one frame of a push.
pub(crate) enum Pushed {
    Accepted(u64),
    Duplicate(u64),
    Rejected(String),
}

/// An answer, or a message the relay sends on its own.
pub(crate) enum Answer {
    Challenge {
        relay_id: Vec<u8>,
        nonce: [u8; 32],
    },
    Welcome {
        epoch: [u8; 16],
        spaces: Vec<SpaceId>,
    },
    Pushed {
        req: u64,
        results: Vec<Pushed>,
    },
    Entries {
        req: Option<u64>,
        space: SpaceId,
        entries: Vec<Listed>,
        head: u64,
    },
    /// The answer to `file-upload`: a URL for each part the relay does
    /// not hold yet, as many as fit into one message, or that its store
    /// holds the file already (RFC 0007, "Stored files").
    FileUpload {
        req: u64,
        /// Each part's number, from 0, and its URL.
        parts: Vec<(u64, String)>,
        stored: bool,
    },
    /// The answer to `file-fetch`: a URL that serves the committed file,
    /// and its sealed size.
    FileFetch {
        req: u64,
        url: String,
        size: u64,
    },
    /// The answer to `file-commit`: the store holds the file.
    FileCommitted {
        req: u64,
    },
    /// The answer to `file-copy`: the store of the space `to` holds it.
    FileCopied {
        req: u64,
    },
    /// An upload URL for a large change, and the id its push names.
    Upload {
        req: u64,
        id: Vec<u8>,
        url: String,
    },
    /// The member was added to `space` while connected (RFC 0007,
    /// decision R13).
    Added {
        space: SpaceId,
    },
    Error {
        req: Option<u64>,
        code: String,
        /// How many seconds to wait before retrying, for `rate_limited`.
        retry_after: Option<u64>,
        /// The control change that removed this member, which the error
        /// that ends a removed member's pull or subscription carries (RFC
        /// 0007, "The errors").
        removal: Option<Entry>,
    },
    /// One page of a space's control changes (RFC 0007, `keys`): the
    /// envelopes, the chain and the other control changes, as one list in
    /// position order. `controls` says whether the answer had key 6: an
    /// older relay answers with the envelopes and the chain alone.
    Keys {
        req: u64,
        entries: Vec<Listed>,
        controls: bool,
        next: Option<u64>,
    },
    /// One page of the person-key records of a space (RFC 0007,
    /// `person-keys`), and the person-key id to ask again after, when more
    /// follow.
    PersonKeys {
        req: u64,
        records: Vec<Record>,
        // The session reads it once it fetches every page (NOC-1025).
        #[cfg_attr(not(test), allow(dead_code))]
        next: Option<[u8; 16]>,
    },
    /// The account's mailbox record, the canonical bytes of its map (RFC
    /// 0019, `mailbox`).
    Mailbox {
        req: u64,
        record: Vec<u8>,
    },
    /// The relay took a pairing request: its id and when it lapses, and
    /// once a device of the account challenged it, the two positions.
    PairingPosted {
        req: u64,
        id: [u8; 16],
        until: u64,
        #[cfg_attr(not(test), allow(dead_code))]
        positions: Option<[u8; 2]>,
    },
    /// The two positions a device of the account drew for this database's
    /// request, live.
    #[cfg_attr(not(test), allow(dead_code))]
    PairingChallenge {
        id: [u8; 16],
        positions: [u8; 2],
    },
    /// A pairing request, to a device that follows the mailbox.
    PairingRequest {
        id: [u8; 16],
        member: [u8; 32],
        posted_at: u64,
        until: u64,
        sealed: Vec<u8>,
    },
    /// The answer to a pairing request, or its decline without sealed
    /// bytes: live without a request id, or the answer to
    /// `pairing-status`.
    PairingReply {
        req: Option<u64>,
        id: [u8; 16],
        sealed: Option<Vec<u8>>,
    },
    /// A pairing request closed, and why, to a device that follows the
    /// mailbox.
    PairingClosed {
        id: [u8; 16],
        /// Why: the SDK forgets a closed request whatever the reason.
        #[cfg_attr(not(test), allow(dead_code))]
        reason: String,
    },
    /// `pong`, `ok` or a type this SDK does not read.
    Other {
        req: Option<u64>,
    },
}

impl Answer {
    /// The message's type, as a log line names it (NOC-1060).
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Answer::Challenge { .. } => "challenge",
            Answer::Welcome { .. } => "welcome",
            Answer::Pushed { .. } => "pushed",
            Answer::Entries { .. } => "entries",
            Answer::FileUpload { .. } => "file-upload",
            Answer::FileFetch { .. } => "file-fetch",
            Answer::FileCommitted { .. } => "file-commit",
            Answer::FileCopied { .. } => "file-copy",
            Answer::Upload { .. } => "upload",
            Answer::Added { .. } => "added",
            Answer::Error { .. } => "error",
            Answer::Keys { .. } => "keys",
            Answer::PersonKeys { .. } => "person-keys",
            Answer::Mailbox { .. } => "mailbox",
            Answer::PairingPosted { .. } => "pairing-posted",
            Answer::PairingRequest { .. } => "pairing-request",
            Answer::PairingChallenge { .. } => "pairing-challenge",
            Answer::PairingReply { .. } => "pairing-reply",
            Answer::PairingClosed { .. } => "pairing-closed",
            Answer::Other { .. } => "another type",
        }
    }

    /// The request id it answers.
    pub(crate) fn req(&self) -> Option<u64> {
        match self {
            Answer::Pushed { req, .. }
            | Answer::PersonKeys { req, .. }
            | Answer::Keys { req, .. }
            | Answer::Upload { req, .. }
            | Answer::FileUpload { req, .. }
            | Answer::FileCommitted { req }
            | Answer::FileCopied { req }
            | Answer::FileFetch { req, .. }
            | Answer::Mailbox { req, .. }
            | Answer::PairingPosted { req, .. } => Some(*req),
            Answer::Entries { req, .. }
            | Answer::Error { req, .. }
            | Answer::Other { req }
            | Answer::PairingReply { req, .. } => *req,
            Answer::Challenge { .. }
            | Answer::Welcome { .. }
            | Answer::Added { .. }
            | Answer::PairingRequest { .. }
            | Answer::PairingChallenge { .. }
            | Answer::PairingClosed { .. } => None,
        }
    }
}

/// A message the relay sent that the SDK cannot read.
#[derive(Debug)]
pub(crate) struct Unreadable;

fn field(map: &BTreeMap<Key, Value>, key: u64) -> Result<&Value, Unreadable> {
    map.get(&Key::Unsigned(key)).ok_or(Unreadable)
}

fn uint(value: &Value) -> Result<u64, Unreadable> {
    match value {
        Value::Unsigned(n) => Ok(*n),
        _ => Err(Unreadable),
    }
}

fn bytes(value: &Value) -> Result<&[u8], Unreadable> {
    match value {
        Value::Bytes(bytes) => Ok(bytes),
        _ => Err(Unreadable),
    }
}

fn fixed<const N: usize>(value: &Value) -> Result<[u8; N], Unreadable> {
    bytes(value)?.try_into().map_err(|_| Unreadable)
}

fn array(value: &Value) -> Result<&[Value], Unreadable> {
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(Unreadable),
    }
}

fn map(value: &Value) -> Result<&BTreeMap<Key, Value>, Unreadable> {
    match value {
        Value::Map(map) => Ok(map),
        _ => Err(Unreadable),
    }
}

fn text(value: &Value) -> Result<&str, Unreadable> {
    match value {
        Value::Text(text) => Ok(text),
        _ => Err(Unreadable),
    }
}

/// Reads one message from the relay.
pub(crate) fn decode(message: &[u8]) -> Result<Answer, Unreadable> {
    let value = cbor::decode(message).map_err(|_| Unreadable)?;
    let m = map(&value)?;
    let req = match m.get(&Key::Unsigned(2)) {
        Some(req) => Some(uint(req)?),
        None => None,
    };
    let kind = text(field(m, 1)?)?;
    if let Some(answer) = pairing::decode(kind, req, m) {
        return answer;
    }
    Ok(match kind {
        "challenge" => Answer::Challenge {
            relay_id: bytes(field(m, 4)?)?.to_vec(),
            nonce: fixed(field(m, 5)?)?,
        },
        "welcome" => Answer::Welcome {
            epoch: fixed(field(m, 4)?)?,
            spaces: array(field(m, 5)?)?
                .iter()
                .map(|space| fixed(space).map(SpaceId))
                .collect::<Result<_, _>>()?,
        },
        "pushed" => Answer::Pushed {
            req: req.ok_or(Unreadable)?,
            results: array(field(m, 3)?)?
                .iter()
                .map(result)
                .collect::<Result<_, _>>()?,
        },
        "entries" => Answer::Entries {
            req,
            space: SpaceId(fixed(field(m, 3)?)?),
            entries: array(field(m, 4)?)?
                .iter()
                .map(entry)
                .collect::<Result<_, _>>()?,
            head: uint(field(m, 5)?)?,
        },
        "keys" => {
            let mut entries = Vec::new();
            for list in [4, 5, 6] {
                if let Some(items) = m.get(&Key::Unsigned(list)) {
                    for item in array(items)? {
                        entries.push(entry(item)?);
                    }
                }
            }
            entries.sort_by_key(|entry| entry.position);
            Answer::Keys {
                req: req.ok_or(Unreadable)?,
                entries,
                controls: m.contains_key(&Key::Unsigned(6)),
                next: match m.get(&Key::Unsigned(7)) {
                    Some(next) => Some(uint(next)?),
                    None => None,
                },
            }
        }
        "person-keys" => Answer::PersonKeys {
            req: req.ok_or(Unreadable)?,
            records: array(field(m, 4)?)?
                .iter()
                .map(record)
                .collect::<Result<_, _>>()?,
            next: match m.get(&Key::Unsigned(5)) {
                Some(next) => Some(fixed(next)?),
                None => None,
            },
        },
        "file-upload" => Answer::FileUpload {
            req: req.ok_or(Unreadable)?,
            parts: files::parts(m)?,
            stored: matches!(m.get(&Key::Unsigned(4)), Some(Value::Bool(true))),
        },
        "file-fetch" => Answer::FileFetch {
            req: req.ok_or(Unreadable)?,
            url: text(field(m, 3)?)?.to_owned(),
            size: uint(field(m, 4)?)?,
        },
        "file-commit" => Answer::FileCommitted {
            req: req.ok_or(Unreadable)?,
        },
        "file-copy" => Answer::FileCopied {
            req: req.ok_or(Unreadable)?,
        },
        "upload" => Answer::Upload {
            req: req.ok_or(Unreadable)?,
            id: bytes(field(m, 3)?)?.to_vec(),
            url: text(field(m, 4)?)?.to_owned(),
        },
        "added" => Answer::Added {
            space: SpaceId(fixed(field(m, 3)?)?),
        },
        "error" => Answer::Error {
            req,
            code: text(field(m, 3)?)?.to_owned(),
            retry_after: match m.get(&Key::Unsigned(4)) {
                Some(seconds) => Some(uint(seconds)?),
                None => None,
            },
            // A removal the SDK cannot read leaves the error as it is: the
            // member stops syncing the space either way.
            removal: m
                .get(&Key::Unsigned(5))
                .and_then(|value| entry(value).ok())
                .and_then(|listed| match listed.carried {
                    Carried::Frame(frame) => Some(Entry {
                        position: listed.position,
                        frame,
                    }),
                    Carried::Download { .. } => None,
                }),
        },
        _ => Answer::Other { req },
    })
}

fn result(value: &Value) -> Result<Pushed, Unreadable> {
    let m = map(value)?;
    if let Some(position) = m.get(&Key::Unsigned(1)) {
        return Ok(Pushed::Accepted(uint(position)?));
    }
    if let Some(position) = m.get(&Key::Unsigned(2)) {
        return Ok(Pushed::Duplicate(uint(position)?));
    }
    Ok(Pushed::Rejected(text(field(m, 3)?)?.to_owned()))
}

/// An entry whose key 3 holds the frame, or a download link `{1: url,
/// 2: size}` for a frame too large for one message.
fn entry(value: &Value) -> Result<Listed, Unreadable> {
    let m = map(value)?;
    let carried = match field(m, 3)? {
        Value::Map(link) => Carried::Download {
            url: text(field(link, 1)?)?.to_owned(),
            size: uint(field(link, 2)?)?,
        },
        frame => Carried::Frame(bytes(frame)?.to_vec()),
    };
    Ok(Listed {
        position: uint(field(m, 1)?)?,
        carried,
    })
}
