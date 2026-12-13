//! `Account::remove_member` (RFC 0009, "Accounts and devices"; RFC 0010,
//! "Losing a device"; NOC-268), and how another device of the account
//! takes the new account key it hands out.
//!
//! `remove_member` runs on a device that holds the account key. It checks
//! the recovery code against the account's recovery key first, so a code
//! that is not the account's removes nothing. When the account space
//! records a newer account key than the device holds, the device takes it
//! first, as the sync does, from the account space it holds or once the
//! sync brings it, waiting a bounded time (NOC-938). Then, under one lock,
//! it removes the lost member ([`super::remove`]) and draws the new account
//! key with the next number, one more than the statement the device holds,
//! which is the account's current one ([`super::renew`]). A recovering
//! device holds no statement, so recovery numbers its key differently
//! (Carsten, 2026-11-12, NOC-285). The device keeps the new key in its key
//! record, so its certificates from now on are under it, and carries the
//! new statement into its spaces.

use std::sync::{Mutex, Weak};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use ncdb_core::keys::RecoveryKey;
use ncdb_core::membership::AccountKeyStatement;
use ncdb_core::recovery::RecoveryCode;

use super::remove::{Removal, check, remove_lost};
use super::renew::{new_key, renew, statements};
use crate::db::{Inner, lock};
use crate::error::{Error, ErrorCode};
use crate::id::SpaceId;
use crate::keys::{self, Home, Keys};
use crate::members::{MemberId, Notice, carry};
use crate::pairing::Account;
use crate::sync::time::{Instant, sleep};

/// What [`Account::remove_member`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Removed {
    /// The spaces the member was removed from, each with `MemberRemoved`'s
    /// notice, in the order of their ids.
    pub removed: Vec<(SpaceId, Notice)>,
    /// The spaces where the member is a member and no device of the
    /// account is an admin, whose admins the app asks to remove it, in the
    /// order of their ids.
    pub ask_admins: Vec<SpaceId>,
    /// `AccountKeyRenewed`: members that have not learnt the new account
    /// key yet still accept the old one.
    pub notice: Notice,
}

impl Account<'_> {
    /// Removes a lost device or an agent of the account, `member`, from
    /// every space where this device is an admin, which rotates each
    /// space key, and from the account space; and, with the recovery code
    /// `words`, renews the account key with the next number and hands it
    /// to each remaining device of the account through the account space
    /// (RFC 0010, "Losing a device"). Another device of the account that
    /// is an admin of a space this device is not in removes the member
    /// there when it reads the account space. Returns the spaces it
    /// removed the member from, the spaces whose admins the app asks, and
    /// the notice `AccountKeyRenewed`.
    ///
    /// When the account space records a newer account key than this
    /// device holds, as after another device of the account renewed it,
    /// the device takes that key first, from the account space it holds
    /// or once the sync brings it, and removes the member on top of it.
    /// It waits up to 10 s for the key; one it cannot take in that time is
    /// `AccountKeyNotTaken`, and the app retries on its own after the next
    /// sync. Once 2 minutes passed since this open database first refused
    /// the member so, a refusal is `RemovalOverdue` instead, and the app
    /// tells the user plainly that the member is not removed yet (NOC-938).
    ///
    /// `words` are read as [`OpenOptions::recover`](crate::OpenOptions)
    /// reads them: words that are not a recovery code are `InvalidValue`,
    /// and a code that is not this account's is `NotAllowed`. A database
    /// that holds no account key, an agent's or one waiting to be paired,
    /// is `NotAllowed`, and so is a device whose own record the account
    /// space marks removed, which never takes a newer key, at once and
    /// without waiting for one; a
    /// member the account space does not record is
    /// `NotFound`, and this database's own member `InvalidValue`. A refused
    /// call removes no one and writes no statement of its own; a newer key
    /// it took stays, as the sync would take it.
    pub async fn remove_member(&self, member: MemberId, words: &str) -> Result<Removed, Error> {
        let code = RecoveryCode::parse(words).map_err(|_| {
            Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::NOT_ARECOVERY_CODE,
            )
        })?;
        let recovery = code.recovery_key();
        let deadline = {
            let inner = lock(&self.db.inner);
            let wait = inner
                .sync
                .as_ref()
                .map_or(Duration::ZERO, |sync| sync.account_key_wait);
            Instant::now() + wait
        };
        loop {
            match self.step(member, &recovery)? {
                Step::Removed {
                    keys,
                    home,
                    statement,
                    removal,
                } => {
                    install(&self.db.inner, keys, home, &statement).await?;
                    lock(&self.db.inner).removals_refused.remove(&member.0.0);
                    return Ok(Removed {
                        removed: removal.removed,
                        ask_admins: removal.ask_admins,
                        notice: Notice::ACCOUNT_KEY_RENEWED,
                    });
                }
                Step::Take(keys, home, statement) => {
                    install(&self.db.inner, keys, home, &statement).await?;
                }
                Step::Wait if Instant::now() < deadline => sleep(LOOK_AGAIN).await,
                Step::Wait => return Err(self.not_taken(member)),
            }
        }
    }

    /// The refusal of a removal whose newer account key this device could
    /// not take in time: `AccountKeyNotTaken`, and `RemovalOverdue` once
    /// [`OVERDUE`] passed since this open database first refused `member`
    /// so (NOC-938).
    fn not_taken(&self, member: MemberId) -> Error {
        let mut inner = lock(&self.db.inner);
        let first = *inner
            .removals_refused
            .entry(member.0.0)
            .or_insert_with(Instant::now);
        if Instant::now().saturating_duration_since(first) >= OVERDUE {
            Error::new(
                ErrorCode::RemovalOverdue,
                crate::texts::error::REMOVAL_OVERDUE,
            )
        } else {
            Error::new(
                ErrorCode::AccountKeyNotTaken,
                crate::texts::error::NEWER_ACCOUNT_KEY_NOT_TAKEN,
            )
        }
    }

    /// One step of [`Account::remove_member`], under the database's lock:
    /// refuses what the call refuses; removes the member and renews the
    /// account key when the device holds the account's newest key; takes
    /// a newer key the account space hands it; or waits for one.
    fn step(&self, member: MemberId, recovery: &RecoveryKey) -> Result<Step, Error> {
        let mut inner = lock(&self.db.inner);
        let held = match &inner.account {
            keys::Account::Holds { statement, .. } => statement.clone(),
            _ => {
                return Err(Error::new(
                    ErrorCode::NotAllowed,
                    crate::texts::error::REMOVE_MEMBER_NEEDS_ACCOUNT_KEY,
                ));
            }
        };
        if recovery.public() != held.recovery_key {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::RECOVERY_CODE_OF_ANOTHER_ACCOUNT,
            ));
        }
        if removed_from_account(&inner)? {
            return Err(Error::new(
                ErrorCode::NotAllowed,
                crate::texts::error::DEVICE_REMOVED_FROM_ACCOUNT,
            ));
        }
        let number = held.number + 1;
        // A newer key comes first: until the device holds it, whether the
        // member can be removed now does not matter, and a space the relay
        // stopped serving is no reason to give up on the key.
        if statements(&inner)?.iter().any(|s| s.number >= number) {
            return Ok(match found_new_key(&inner) {
                Some((keys, home, statement)) => Step::Take(keys, home, statement),
                None => Step::Wait,
            });
        }
        check(&inner, member.0)?;
        let removal = remove_lost(&mut inner, member.0)?;
        let (statement, key) = renew(&mut inner, recovery, number)?;
        Ok(Step::Removed {
            keys: holding(&inner, key, statement.clone()),
            home: inner.home.clone(),
            statement,
            removal,
        })
    }
}

/// Whether the account removed this device, which then never takes a
/// newer account key: the account space, whose records the account's
/// devices sign, records its own member record removed. A relay's answer
/// that it no longer serves the account space signs nothing, and is no
/// reason (NOC-938).
fn removed_from_account(inner: &Inner) -> Result<bool, Error> {
    let me = inner.member.key().id().0;
    Ok(super::member_rows(inner)?
        .values()
        .any(|record| record.member == me && record.removed))
}

/// How long after the first `AccountKeyNotTaken` for a member
/// [`Account::remove_member`] refuses it with `RemovalOverdue` instead
/// (NOC-938).
const OVERDUE: Duration = Duration::from_secs(2 * 60);

/// How often [`Account::remove_member`] looks again for a newer account
/// key while it waits for one.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What one step of [`Account::remove_member`] found.
enum Step {
    /// The member is removed and the new key drawn; the key record waits
    /// to be kept.
    Removed {
        keys: Keys,
        home: Home,
        statement: AccountKeyStatement,
        removal: Removal,
    },
    /// The account space hands this device a newer key, to take first.
    Take(Keys, Home, AccountKeyStatement),
    /// The account space records a newer key it hands this device none of.
    Wait,
}

/// The key record of the database with `key` and its `statement` as the
/// account key it holds.
fn holding(inner: &Inner, key: SigningKey, statement: AccountKeyStatement) -> Keys {
    Keys {
        member: inner.member.clone(),
        account: keys::Account::Holds { key, statement },
        code: inner.code.clone(),
        upgraded: false,
    }
}

/// The key record that holds the newer account key the account space
/// hands this device, with the database's home and the key's statement;
/// None when it hands none newer than the one the database holds.
fn found_new_key(inner: &Inner) -> Option<(Keys, Home, AccountKeyStatement)> {
    match new_key(inner) {
        Ok(Some((statement, key))) if newer(&inner.account, &statement) => Some((
            holding(inner, key, statement.clone()),
            inner.home.clone(),
            statement,
        )),
        _ => None,
    }
}

/// Keeps `keys` as the database's key record, holds its account key from
/// now on, unless the database took a newer one meanwhile, and carries
/// its statement into the database's spaces.
async fn install(
    inner: &Mutex<Inner>,
    keys: Keys,
    home: Home,
    statement: &AccountKeyStatement,
) -> Result<(), Error> {
    home.save(&keys).await?;
    let mut inner = lock(inner);
    if !newer(&inner.account, statement) {
        return Ok(());
    }
    inner.account = keys.account;
    carry(&mut inner, statement)?;
    Ok(())
}

/// Whether `statement` is a newer statement of the account whose key
/// `account` holds.
fn newer(account: &keys::Account, statement: &AccountKeyStatement) -> bool {
    match account {
        keys::Account::Holds {
            statement: held, ..
        } => held.recovery_key == statement.recovery_key && held.number < statement.number,
        _ => false,
    }
}

/// Takes a newer account key the account space hands this device, if
/// there is one (RFC 0010, "Losing a device", step 3): keeps it in the key
/// record, so that the device's certificates are under it from now on,
/// and carries its statement into the device's spaces. The sync calls it
/// after each round of pulls. A key record that cannot be kept leaves the
/// device on its old key, and the next round tries again.
pub(crate) async fn take_new_key(db: &Weak<Mutex<Inner>>) {
    let Some(db) = db.upgrade() else {
        return;
    };
    let found = found_new_key(&lock(&db));
    if let Some((keys, home, statement)) = found {
        let _ = install(&db, keys, home, &statement).await;
    }
}
