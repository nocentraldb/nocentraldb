//! An account with a recovery key and its devices, for the tests of the
//! pairing mailbox (RFC 0019): a relay that serves the account, a clock
//! each test sets, device certificates and mailbox records.

use std::cell::Cell;
use std::collections::BTreeSet;

use ed25519_dalek::SigningKey;
use ncdb_core::ids::MemberId;
use ncdb_core::keys::RecoveryKey;
use ncdb_core::mailbox::MailboxRecord;
use ncdb_core::membership::{AccountKeyStatement, Certificate, MemberKind};
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{Config, Relay};

use super::TempDir;
use super::genesis::{certified, statement};
use super::space::{Who, key};

thread_local! {
    /// The relay's clock in this test's thread, in milliseconds.
    static NOW: Cell<u64> = const { Cell::new(START) };
}

/// Where the clock of every test starts.
pub const START: u64 = 1_700_000_000_000;

/// 10 minutes, in milliseconds.
pub const LIFE: u64 = 10 * 60 * 1000;

/// Sets the relay's clock of this test.
pub fn set_now(now: u64) {
    NOW.with(|cell| cell.set(now));
}

fn now() -> u64 {
    NOW.with(Cell::get)
}

pub fn recovery() -> RecoveryKey {
    RecoveryKey::from_code(&[0x19; 16])
}

/// The account's identity.
pub fn identity() -> [u8; 32] {
    recovery().public()
}

/// The account key with this statement number.
pub fn account_key(number: u64) -> SigningKey {
    SigningKey::from_bytes(&[0x90 + number as u8; 32])
}

/// A device of the account, certified by the account key `number`.
pub fn device(who: Who, number: u64) -> Certificate {
    certified(who, &account_key(number), &recovery(), number)
}

/// The mailbox record the account key `number` signs.
pub fn record(number: u64) -> MailboxRecord {
    let account = account_key(number);
    signed(
        &account,
        statement(&recovery(), &account, number),
        [0x40 + number as u8; 32],
    )
}

/// An agent of the account.
pub fn agent(who: Who) -> Certificate {
    let account = account_key(1);
    Certificate::sign(&account, key(who).id(), MemberKind::Agent).with_statement(statement(
        &recovery(),
        &account,
        1,
    ))
}

/// A relay on a fresh SQLite database that serves the account by its
/// allowlist, with this thread's clock, set back to [`START`].
pub fn relay() -> (Relay<SqliteStore>, TempDir) {
    set_now(START);
    let dir = TempDir::new();
    let mut config = Config::new(BTreeSet::from([identity()]));
    config.clock = now;
    (Relay::new(dir.store(), config), dir)
}

/// A relay that serves no account.
pub fn stranger_relay() -> (Relay<SqliteStore>, TempDir) {
    set_now(START);
    let dir = TempDir::new();
    let mut config = Config::new(BTreeSet::new());
    config.clock = now;
    (Relay::new(dir.store(), config), dir)
}

/// The member id of `who`.
pub fn member(who: Who) -> MemberId {
    key(who).id()
}

/// Sealed request bytes of the right length that tell `n` apart.
pub fn sealed_request(n: u8) -> Vec<u8> {
    vec![n; 317]
}

/// Sealed answer bytes of the right length.
pub fn sealed_answer(n: u8) -> Vec<u8> {
    vec![n; 398]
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
