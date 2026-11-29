//! `Account::origin()` (RFC 0009, "Accounts and devices"; RFC 0010, "The
//! account space"; Carsten, 2026-11-29, NOC-586): how this database came
//! to the account it is in, so that an app seeds its first data only on
//! the database that created the account. The database keeps it in the
//! table `origin` beside its log (`ncdb_core::view::Origin`): the open
//! that draws the account writes `created`, the open that recovers it
//! `recovered`, and a completed pairing `paired`.

use ncdb_core::view::Origin;

use crate::pairing::Account;

/// How a database came to its account, from [`Account::origin`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AccountOrigin {
    /// This database drew the account: the app seeds its first data here.
    Created,
    /// This database completed a pairing with a device of the account:
    /// the account's data reaches it through sync.
    Paired,
    /// This database recovered the account from its recovery code.
    Recovered,
}

impl AccountOrigin {
    /// The name the TypeScript SDK gives it: `"created"`, `"paired"` or
    /// `"recovered"`.
    pub fn as_str(self) -> &'static str {
        Origin::from(self).as_str()
    }
}

impl From<Origin> for AccountOrigin {
    fn from(origin: Origin) -> AccountOrigin {
        match origin {
            Origin::Created => AccountOrigin::Created,
            Origin::Paired => AccountOrigin::Paired,
            Origin::Recovered => AccountOrigin::Recovered,
        }
    }
}

impl From<AccountOrigin> for Origin {
    fn from(origin: AccountOrigin) -> Origin {
        match origin {
            AccountOrigin::Created => Origin::Created,
            AccountOrigin::Paired => Origin::Paired,
            AccountOrigin::Recovered => Origin::Recovered,
        }
    }
}

impl Account<'_> {
    /// Whether this database created its account, paired into it or
    /// recovered it (RFC 0010, "The account space"). `None` while the
    /// database waits to be paired, and for a sub-agent, which holds no
    /// account.
    pub fn origin(&self) -> Option<AccountOrigin> {
        self.db.lock().origin.map(AccountOrigin::from)
    }
}
