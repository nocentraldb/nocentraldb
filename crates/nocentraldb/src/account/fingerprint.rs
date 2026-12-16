//! `Account::fingerprint()` and `Account::fingerprint_words_match` (RFC
//! 0009, "Accounts and devices"; RFC 0019, "R2. The fingerprint as words";
//! NOC-994): the fingerprint of this database's own account, for a person
//! to compare it on a device they trust after a pairing, and a check of a
//! few words they typed against it.

use crate::error::{Error, ErrorCode};
use crate::keys;
use crate::members::Fingerprint;
use crate::pairing::Account;

impl Account<'_> {
    /// The fingerprint of this database's account: over its recovery key,
    /// the account's identity, so the same on every device and agent of
    /// the account and the one `members().list()` gives as `account` for
    /// this database's own member. It shows as digits
    /// ([`Display`](std::fmt::Display)) and as 32 words
    /// ([`Fingerprint::words`]). `None` while the database waits to be
    /// paired, and for a sub-agent, which holds no account.
    pub fn fingerprint(&self) -> Option<Fingerprint> {
        own(&self.db.lock().account)
    }

    /// Whether each word matches this database's account fingerprint word
    /// at its position, counted from 1 as [`Fingerprint::words`] lists
    /// them; letter case and the spacing around a word do not matter. The
    /// answer says only whether all match, never which word did not. A
    /// database without an account matches no words. No words, or a
    /// position outside 1 to 32, fail with `InvalidValue`.
    pub fn fingerprint_words_match(&self, words: &[(usize, &str)]) -> Result<bool, Error> {
        if words.is_empty() {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::FINGERPRINT_WORDS_NONE,
            ));
        }
        if let Some((position, _)) = words.iter().find(|(p, _)| !(1..=32).contains(p)) {
            return Err(Error::new(
                ErrorCode::InvalidValue,
                crate::texts::error::fingerprint_position_outside(position),
            ));
        }
        let Some(fingerprint) = self.fingerprint() else {
            return Ok(false);
        };
        let own = fingerprint.words();
        Ok(words
            .iter()
            .all(|(position, word)| own[position - 1].to_lowercase() == word.trim().to_lowercase()))
    }
}

/// The fingerprint of the account `account` holds a statement of.
fn own(account: &keys::Account) -> Option<Fingerprint> {
    match account {
        keys::Account::Holds { statement, .. } | keys::Account::Agent { statement, .. } => {
            Some(Fingerprint::account(statement.recovery_key))
        }
        keys::Account::None => None,
    }
}
