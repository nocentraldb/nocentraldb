//! How the database came to the account it is in (RFC 0010, "The account
//! space"; Carsten, 2026-11-29, NOC-586): it drew the account itself
//! (`created`), completed a pairing (`paired`), or recovered the account
//! from its recovery code (`recovered`). The SDKs read it as
//! `db.account.origin` and `Account::origin()`, so that an app seeds its
//! first data only where the account was created.
//!
//! The table `origin` holds at most one row. Like `joined`, it lives in
//! the member's SQLite file beside the view but is no part of it: no fold
//! computes it, so neither folding the log again nor a rebuild touches it.
//! Unlike `joined`, nothing deletes it once the account space arrives. A
//! database from before the table gains it, empty, the next time it opens
//! (`CREATE TABLE IF NOT EXISTS`), so the view format version stays 2.

use rusqlite::OptionalExtension;

use super::{Error, View};

/// How the database came to its account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// The database drew the account itself.
    Created,
    /// The database completed a pairing with a device of the account.
    Paired,
    /// The database recovered the account from its recovery code.
    Recovered,
}

impl Origin {
    /// The name both SDKs give it, and the value the table keeps.
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Created => "created",
            Origin::Paired => "paired",
            Origin::Recovered => "recovered",
        }
    }

    fn from_str(text: &str) -> Option<Origin> {
        match text {
            "created" => Some(Origin::Created),
            "paired" => Some(Origin::Paired),
            "recovered" => Some(Origin::Recovered),
            _ => None,
        }
    }
}

impl View {
    /// Keeps how the database came to its account, in place of what it
    /// kept before.
    pub fn set_origin(&mut self, origin: Origin) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO origin (id, origin) VALUES (1, ?1) \
             ON CONFLICT (id) DO UPDATE SET origin = excluded.origin",
            [origin.as_str()],
        )?;
        Ok(())
    }

    /// Forgets it, when the pairing that set it did not complete.
    pub fn clear_origin(&mut self) -> Result<(), Error> {
        self.conn.execute("DELETE FROM origin", [])?;
        Ok(())
    }

    /// How the database came to its account, or `None` when it keeps
    /// nothing: it waits to be paired, or it is from before the table.
    pub fn origin(&self) -> Result<Option<Origin>, Error> {
        let text: Option<String> = self
            .conn
            .query_row("SELECT origin FROM origin WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        // The table's CHECK admits only the three names.
        Ok(text.as_deref().and_then(Origin::from_str))
    }
}
