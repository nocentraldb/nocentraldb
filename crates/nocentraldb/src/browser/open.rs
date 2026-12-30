//! Opening a database on OPFS (RFC 0009, "The Rust SDK"): the browser
//! branch of [`Db::open`].

use crate::error::Error;
use crate::{Db, OpenOptions, keys};

use super::{Lost, place_with};

/// Opens the browser database `name` on OPFS. The TypeScript SDK refuses a
/// lost database on its page (NOC-445), so the bridge's opens leave that to
/// the page; the Rust SDK's own opens refuse it with `StorageLost`. A
/// failed open of the Rust SDK leaves no database of the worker open, so it
/// gives the storage back, as a dropped one does (Carsten, 2026-12-12,
/// NOC-922 Q3 B).
pub(crate) async fn open(options: OpenOptions, name: String) -> Result<Db, Error> {
    let page = options.page;
    let opened = placed(options, name).await;
    if opened.is_err() && !page {
        crate::delete::release_if_idle();
    }
    opened
}

async fn placed(options: OpenOptions, name: String) -> Result<Db, Error> {
    let code = options.recovery_code()?;
    let drawn = std::cell::Cell::new(false);
    let lost = match options.page {
        true => Lost::OpenEmpty,
        false => Lost::Refuse,
    };
    let mut placed = place_with(&name, lost, || {
        drawn.set(true);
        options.new_keys(code.as_ref())
    })
    .await?;
    ncdb_core::open_marks::mark("db.place");
    placed.drawn = drawn.get();
    Db::open_placed(options, None, &keys::store::platform, Some(placed))?
        .finish()
        .await
}

/// Opens the browser database `name` on OPFS as the member `keys` give, as
/// a fresh database draws its own: a test shares a space between it and a
/// database of the same account in memory.
#[cfg(test)]
pub(crate) async fn open_as(
    options: OpenOptions,
    name: &str,
    member: keys::Keys,
) -> Result<Db, Error> {
    let mut placed = place_with(name, Lost::Refuse, || member).await?;
    placed.drawn = true;
    Db::open_placed(options, None, &keys::store::platform, Some(placed))?
        .finish()
        .await
}
