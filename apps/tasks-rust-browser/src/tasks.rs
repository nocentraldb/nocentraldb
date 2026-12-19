//! What the example does, through the public Rust SDK (RFC 0009): it opens
//! a database, writes tasks, reads them through the declared index
//! `byStatus`, and waits for the relay and for streams.

use std::future::poll_fn;
use std::pin::Pin;

use futures_core::Stream;
use nocentraldb::{Connection, Db, Error, IncomingPairing, ObjectId, OpenOptions, SpaceId, Value};

/// The schema of `apps/tasks-rust`: one collection, `tasks`, with a
/// `title` and a `status` of `open` or `done`, and the index `byStatus`.
pub const LOCK: &str = include_str!("../../tasks-rust/model.lock.json");

const TASKS: &str = "tasks";
const BY_STATUS: &str = "byStatus";
/// How many tasks a list reads.
const PAGE: usize = 200;

/// Why a call failed: the SDK's error code, then its message, so that the
/// page can tell `UnknownMailbox` from other failures.
pub type Failed = String;

/// The text of an SDK error.
pub fn failed(error: Error) -> Failed {
    format!("{:?}: {error}", error.code())
}

/// The name of the example's database in a browser.
pub const NAME: &str = "tasks";

/// Opens this device's database, syncing with `relay` when one is given;
/// with `pairing`, as a new device that waits to be paired. In a browser
/// it lives on OPFS under [`NAME`], so a reload opens the same device;
/// natively, for the tests, in memory.
pub async fn open(relay: Option<&str>, pairing: bool) -> Result<Db, Failed> {
    let mut options = place(OpenOptions::new(LOCK));
    if let Some(url) = relay {
        options = options.relay(url);
    }
    if pairing {
        options = options.pairing();
    }
    Db::open(options).await.map_err(failed)
}

/// Where the database lives: on OPFS in a browser.
#[cfg(target_arch = "wasm32")]
fn place(options: OpenOptions) -> OpenOptions {
    options.browser(NAME)
}

/// Where the database lives: in memory natively, for the tests.
#[cfg(not(target_arch = "wasm32"))]
fn place(options: OpenOptions) -> OpenOptions {
    options.in_memory()
}

/// Deletes this device's closed database with its keys; with
/// `discard_unconfirmed`, also when it holds changes no relay confirmed.
#[cfg(target_arch = "wasm32")]
pub async fn delete(discard_unconfirmed: bool) -> Result<(), Failed> {
    let options = nocentraldb::DeleteDatabase {
        discard_unconfirmed,
        ..nocentraldb::DeleteDatabase::default()
    };
    nocentraldb::delete_browser_database_with(NAME, options)
        .await
        .map_err(failed)
}

/// Adds an open task titled `title` to `space`.
pub async fn add(db: &Db, space: SpaceId, title: &str) -> Result<ObjectId, Failed> {
    let space = db.spaces().get(space).await.map_err(failed)?;
    let written = space
        .write(|tx| {
            tx.create(
                TASKS,
                [("title", Value::from(title)), ("status", "open".into())],
            )?;
            Ok(())
        })
        .await
        .map_err(failed)?;
    Ok(written.ids[0])
}

/// The titles of the open tasks of every space, in title order, read
/// through the index `byStatus`.
pub async fn open_titles(db: &Db) -> Result<Vec<String>, Failed> {
    let query = db.index(TASKS, BY_STATUS).map_err(failed)?.take(PAGE);
    titles(&db.find(query).await.map_err(failed)?.items)
}

/// The titles of the open tasks among `items`, in their order.
fn titles(items: &[nocentraldb::Object]) -> Result<Vec<String>, Failed> {
    let mut titles = Vec::new();
    for task in items {
        if task.get::<&str>("status").map_err(failed)? == Some("open") {
            let title = task.get::<&str>("title").map_err(failed)?;
            titles.push(title.unwrap_or("").to_owned());
        }
    }
    Ok(titles)
}

/// Waits until the database is connected and the relay confirmed every
/// change it wrote.
pub async fn until_synced(db: &Db) {
    let mut sync = db.sync().subscribe();
    while let Some(status) = next(&mut sync).await {
        if status.connection == Connection::Connected && status.unconfirmed == 0 {
            return;
        }
    }
}

/// Waits until the index lists an open task titled `title`.
pub async fn until_listed(db: &Db, title: &str) -> Result<(), Failed> {
    let query = db.index(TASKS, BY_STATUS).map_err(failed)?.take(PAGE);
    let mut pages = db.subscribe(query);
    while let Some(page) = next(&mut pages).await {
        if titles(&page.map_err(failed)?.items)?
            .iter()
            .any(|t| t == title)
        {
            return Ok(());
        }
    }
    Err("the subscription ended".to_owned())
}

/// The pairing requests in the account's mailbox, as a device of the
/// account follows them (RFC 0019, "In the SDK"): the relay holds the
/// account's mailbox while a device follows it, so a new device can post
/// its request only then.
pub type Requests = Box<dyn Stream<Item = Vec<IncomingPairing>> + Unpin>;

/// Follows the account's pairing requests until the stream is dropped.
pub fn follow_pairing(db: &Db) -> Result<Requests, Failed> {
    let account = db.account();
    let requests = account.pairing_requests().map_err(failed)?;
    Ok(Box::new(requests.subscribe()))
}

/// Waits for the next pairing request `requests` brings and challenges it:
/// the SDK draws two positions and sends them to the new device, which
/// shows its two words at them (RFC 0019, "The challenge"). Returns the
/// request, for [`accept_pairing`], and the two positions.
pub async fn challenge_pairing(
    requests: &mut Requests,
) -> Result<(IncomingPairing, [usize; 2]), Failed> {
    while let Some(list) = next(requests).await {
        let Some(request) = list.into_iter().next() else {
            continue;
        };
        let positions = request.challenge().await.map_err(failed)?;
        return Ok((request, positions));
    }
    Err("the requests ended".to_owned())
}

/// Accepts the challenged `request` with the two words the new device
/// shows, which a person types, in their order. Returns how many spaces
/// the new device was added to.
pub async fn accept_pairing(request: &IncomingPairing, words: &[String]) -> Result<usize, Failed> {
    let typed = |i: usize| words.get(i).map_or("", String::as_str);
    let accepted = request.accept([typed(0), typed(1)]).await.map_err(failed)?;
    Ok(accepted.added.len())
}

/// The next item of `stream`.
async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
