//! An account with a recovery key, its devices and its mailbox record, and
//! the pairing messages a member sends, for the tests of the pairing
//! mailbox over a real socket (RFC 0019, "In the protocol").

use ed25519_dalek::SigningKey;
use ncdb_core::cbor::Value;
use ncdb_core::keys::RecoveryKey;
use ncdb_core::mailbox::MailboxRecord;
use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind};

use super::space::{Who, key};
use super::{Client, bytes, field, kind, message, uint};

pub fn recovery() -> RecoveryKey {
    RecoveryKey::from_code(&[0x19; 16])
}

/// The account's identity.
pub fn identity() -> [u8; 32] {
    recovery().public()
}

fn account_key() -> SigningKey {
    SigningKey::from_bytes(&[0x91; 32])
}

fn statement() -> AccountKeyStatement {
    AccountKeyStatement::sign(&recovery(), account_key().verifying_key().to_bytes(), 1)
}

/// A device of the account.
pub fn device(who: Who) -> Certificate {
    Certificate::sign(&account_key(), key(who).id(), MemberKind::Device).with_statement(statement())
}

/// The account's mailbox record.
pub fn record() -> MailboxRecord {
    signed(&account_key(), statement(), [0x44; 32])
}

/// The member id of `who`, as bytes.
pub fn member(who: Who) -> Vec<u8> {
    key(who).id().0.to_vec()
}

fn blob(bytes: &[u8]) -> Value {
    Value::Bytes(bytes.to_vec())
}

/// `follow-mailbox {req, certificate, record}` of the device `who`.
pub fn follow(req: u64, who: Who) -> Value {
    message(
        "follow-mailbox",
        Some(req),
        &[
            (3, blob(&device(who).encode())),
            (4, blob(&record().encode())),
        ],
    )
}

/// `wait-pairing {req, identity}`.
pub fn wait(req: u64) -> Value {
    message("wait-pairing", Some(req), &[(3, blob(&identity()))])
}

/// `request-pairing {req, identity, sealed}`, the sealed bytes all `n`.
pub fn request(req: u64, n: u8) -> Value {
    message(
        "request-pairing",
        Some(req),
        &[(3, blob(&identity())), (4, blob(&[n; 317]))],
    )
}

/// `answer-pairing {req, request id, sealed}`; `None` declines.
pub fn answer(req: u64, id: &[u8], n: Option<u8>) -> Value {
    let mut fields = vec![(3, blob(id))];
    if let Some(n) = n {
        fields.push((4, blob(&[n; 398])));
    }
    message("answer-pairing", Some(req), &fields)
}

/// `challenge-pairing {req, request id, positions}`.
pub fn challenge(req: u64, id: &[u8], positions: [u64; 2]) -> Value {
    message(
        "challenge-pairing",
        Some(req),
        &[
            (3, blob(id)),
            (4, Value::Array(positions.map(Value::Unsigned).to_vec())),
        ],
    )
}

/// `send-pairing {req, member id, sealed}`.
pub fn send(req: u64, to: Who, n: u8) -> Value {
    message(
        "send-pairing",
        Some(req),
        &[(3, blob(&member(to))), (4, blob(&[n; 398]))],
    )
}

/// A message with only a request id, of this type, about request `id`.
pub fn about(kind: &str, req: u64, id: &[u8]) -> Value {
    message(kind, Some(req), &[(3, blob(id))])
}

/// Asserts `ok {req}`.
pub fn assert_ok(answer: &Value, req: u64) {
    assert_eq!(kind(answer), "ok", "{answer:?}");
    assert_eq!(uint(field(answer, 2)), req);
}

/// Sends a wait or a request and returns its request id and until, from
/// `pairing-posted`.
pub async fn post(client: &mut Client, value: &Value, req: u64) -> (Vec<u8>, u64) {
    let posted = client.ask(value).await;
    assert_eq!(kind(&posted), "pairing-posted", "{posted:?}");
    assert_eq!(uint(field(&posted, 2)), req);
    (bytes(field(&posted, 3)).to_vec(), uint(field(&posted, 4)))
}

/// Follows the mailbox as `who` and asserts `ok`.
pub async fn follows(client: &mut Client, req: u64, who: Who) {
    let answer = client.ask(&follow(req, who)).await;
    assert_ok(&answer, req);
}

/// The next message on a follower's connection that is not the
/// `pairing-request` of `id` again. A device that follows a mailbox is
/// listed before it reads the open requests, so a request posted in
/// between reaches it twice, live and replayed, in either order.
pub async fn recv_past(client: &mut Client, id: &[u8]) -> Value {
    loop {
        let next = client.recv().await;
        if kind(&next) != "pairing-request" || bytes(field(&next, 3)) != id {
            return next;
        }
    }
}

/// Nothing but a repeat of the `pairing-request` of `id` arrives on a
/// follower's connection within `ms` milliseconds; see [`recv_past`].
pub async fn quiet_past(client: &mut Client, ms: u64, id: &[u8]) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
    while let Ok(next) = tokio::time::timeout_at(deadline, client.recv()).await {
        assert!(
            kind(&next) == "pairing-request" && bytes(field(&next, 3)) == id,
            "unexpected: {next:?}"
        );
    }
}

/// Sends `value` on a follower's connection and returns the answer, past
/// any repeat of the `pairing-request` of `id`.
pub async fn ask_past(client: &mut Client, value: &Value, id: &[u8]) -> Value {
    client.send(value).await;
    recv_past(client, id).await
}

/// Follows the mailbox as `who` while the request `id` is open, and
/// asserts `ok`. The relay lists the device among the followers before it
/// answers, so the live `pairing-request` of `id`, posted by another
/// connection at that moment, may come before the `ok`; it is skipped.
pub async fn follows_past(client: &mut Client, req: u64, who: Who, id: &[u8]) {
    let answer = ask_past(client, &follow(req, who), id).await;
    assert_ok(&answer, req);
}

/// Asserts `pairing-closed {request id, reason}`.
pub fn assert_closed(message: &Value, id: &[u8], reason: &str) {
    assert_eq!(kind(message), "pairing-closed", "{message:?}");
    assert_eq!(bytes(field(message, 3)), id);
    assert_eq!(super::text(field(message, 4)), reason);
}

/// Signs a mailbox record as a device of the account does: the account
/// key signs the record's digest.
pub fn signed(
    account: &SigningKey,
    statement: AccountKeyStatement,
    mailbox_key: [u8; 32],
) -> MailboxRecord {
    let mut record = MailboxRecord {
        statement,
        mailbox_key,
        signature: [0; 64],
    };
    record.signature = ed25519_dalek::Signer::sign(account, &record.digest()).to_bytes();
    record
}
