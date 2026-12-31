//! Syncing with one relay (RFC 0009, "Sync and status"; RFC 0007, "The
//! protocol" and "Island mode"). A database opened with
//! [`OpenOptions::relay`](crate::OpenOptions::relay) syncs on a thread of
//! its own, with a tokio runtime of its own, so the app needs none; in the
//! browser, on the event loop of the page or worker that opened it, over
//! the browser's WebSocket (`transport`; NOC-175). Every
//! call of the app stays on the device; syncing only folds what it pulls
//! and records what the relay answered, and reports it in
//! [`Db::sync`].
//!
//! `run` keeps one connection up and reconnects with backoff and jitter;
//! `session` serves one connection; `apply` changes the database for it,
//! under the database's lock; `wire` reads and writes RFC 0007's messages.
//!
//! A space this member was added to is synced and folded, and
//! [`Spaces::get`](crate::Spaces::get) gives the handle that writes into
//! it.
//!
//! `status` follows the report and the confirmation of one write; `pause`
//! stops and restarts syncing; `again` pushes a refused change once more
//! when the member's own fold newly accepts it (RFC 0008, "How the relay
//! applies the rules"); `large`
//! carries a change too large for one message through the relay's upload
//! and download URLs (RFC 0007, "Large changes"), with the small HTTP/1.1
//! client of `http`, or in the browser with `fetch()` (`http_browser`).
//!
//! **What this does not do yet.** The per-space `status` of RFC 0009 is
//! not built: the relay's refusals are recorded per change in the log, by
//! the same code `SyncStatus::error` would show (NOC-188), and
//! [`SyncStatus`] counts them. A log written before NOC-188 may hold a
//! relay's own text there, so the API that first shows a refusal's code
//! must read it through `wire::mapped_code`. The relay is reached over plain
//! WebSocket over TLS (`wss://`) or, on a local network, without it
//! (`ws://`); its upload and download URLs likewise over `https://` or
//! `http://`. TLS verifies the relay against the platform's trust store
//! (`tls`), or in the browser against the browser's.

pub(crate) mod acknowledge;
mod again;
mod apply;
mod finalize;
// A test's hold on `Db::open` before the cursors load (NOC-950).
#[cfg(test)]
pub(crate) mod hold;
#[cfg(not(target_arch = "wasm32"))]
mod http;
#[cfg(target_arch = "wasm32")]
#[path = "http_browser.rs"]
mod http;
// A test's hold on the parts of stored files the SDK puts (NOC-853).
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod http_faults;
mod large;
#[cfg(any(test, feature = "bridge"))]
pub(crate) mod large_put;
mod look_again;
mod merge;
mod pages;
mod pause;
pub(crate) mod person_keys;
#[cfg(test)]
mod person_keys_tests;
#[cfg(test)]
mod person_keys_wire_tests;
mod push_order;
mod run;
mod session;
mod status;
pub(crate) mod time;
#[cfg(test)]
mod time_tests;
#[cfg(not(target_arch = "wasm32"))]
mod tls;
mod trace;
mod transport;
pub(crate) mod wire;

use std::collections::{BTreeMap, BTreeSet};

use ncdb_core::ids::{ChangeId as CoreChangeId, SpaceId as CoreSpaceId};
use tokio::sync::watch;

use crate::db::{Db, Inner};

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use finalize::set_finalize_after;
pub(crate) use http::get_from as get_file;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use merge::set_merge_delay;
pub(crate) use person_keys::accept_kept as accept_kept_person_key;
#[cfg_attr(not(test), allow(unused_imports))]
pub(crate) use person_keys::put as put_person_keys;
pub(crate) use person_keys::put_one as put_person_key;
pub(crate) use person_keys::restore as restore_person_keys;
pub(crate) use run::start;
pub(crate) use run::{FIRST as FIRST_WAIT, LONGEST as LONGEST_WAIT};
#[cfg(test)]
pub(crate) use status::WATCH_READS;
pub(crate) use status::{Notify, Same, follow};
#[cfg(any(test, feature = "bridge"))]
pub(crate) use status::{Watch, watch};
pub(crate) use wire::Record;

/// The state of the relay connection (RFC 0009, "Sync and status").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Connection {
    /// Connected and authenticated.
    Connected,
    /// Opening a connection.
    Connecting,
    /// No relay reachable; the SDK retries with backoff.
    Offline,
    /// Syncing was paused by the app.
    Paused,
    /// The database was opened without a relay.
    None,
}

/// What [`SyncReport::current`] reports: how far this member's copy is
/// synced with the relay.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyncStatus {
    /// The state of the relay connection.
    pub connection: Connection,
    /// This member's changes the relay has neither confirmed nor refused.
    pub unconfirmed: u64,
    /// This member's changes the relay refused. They stay folded on this
    /// member (RFC 0002, "A change the relay refuses after the member folded it").
    pub refused: u64,
    /// Whether the relay was restored and the SDK is pushing again what it
    /// lost (RFC 0007, "Restores and the relay epoch").
    pub epoch_changed: bool,
    /// The last error of syncing; never content. Either an error that
    /// stops syncing, by its RFC 0007 code, such as
    /// `unsupported_version`, or `upload_failed` while a large change's
    /// upload URL refuses its upload, which keeps the connection and
    /// retries the upload after a backoff until one goes through (Carsten,
    /// 2026-11-16, NOC-349). While the relay's endpoint refuses the
    /// connection with HTTP 401 or 403, as an authorizer on `$connect`
    /// refuses a token that expired, it is `connect_refused`; while the
    /// app's function of [`OpenOptions::relay_with`](crate::OpenOptions::relay_with)
    /// fails, gives no relay URL or gives none within 30 s,
    /// `relay_url_failed`. Both keep the SDK
    /// retrying with backoff, and a connection that goes through clears
    /// them (NOC-496). A code the relay sent that
    /// RFC 0007 does not list shows as `unknown_error`, so the relay's own
    /// text never reaches the app (NOC-146). Once the relay answered
    /// `not_member` or `removed_member` for a space, that code stays here,
    /// since the space is no longer synced, while no error of the
    /// connection replaces it and until the relay says, with `added`, that
    /// the member was added again to every space it stopped. Once the
    /// relay answered `compacted` for a space, that code stays here in the
    /// same way until the database is opened again: this SDK cannot fetch
    /// the archive, so it stops syncing only that space, folds nothing of
    /// it and does not ask the relay for it again, while every other space
    /// keeps syncing (NOC-630).
    pub error: Option<String>,
}

/// The sync report of a database, from [`Db::sync`].
#[derive(Debug)]
pub struct SyncReport<'a> {
    db: &'a Db,
}

impl Db {
    /// The report of the relay connection and of what syncing found.
    pub fn sync(&self) -> SyncReport<'_> {
        SyncReport { db: self }
    }
}

impl SyncReport<'_> {
    /// The report as it is now. It counts the relay's answers that
    /// another handle of the same database recorded too (NOC-913).
    pub fn current(&self) -> SyncStatus {
        let mut inner = self.db.lock();
        // A read that fails keeps the counts the view holds.
        let _ = inner.view.read_answers_from_elsewhere();
        status(&inner)
    }

    /// Tells the sync that the network came back, as a page's `online`
    /// or its becoming visible again says: a wait between two attempts
    /// ends after 0–1 s of jitter, and the backoff starts over (Carsten,
    /// 2026-12-02, NOC-757). A connection that is up is kept.
    #[cfg_attr(not(any(test, feature = "bridge")), allow(dead_code))]
    pub(crate) fn network_returned(&self) {
        if let Some(sync) = self.db.lock().sync.as_ref() {
            sync.back.send_replace(());
        }
    }
}

/// The sync status of the database `inner`.
fn status(inner: &Inner) -> SyncStatus {
    let (unconfirmed, refused) = apply::own_counts(inner);
    let sync = inner.sync.as_ref();
    SyncStatus {
        connection: sync.map_or(Connection::None, |s| s.connection),
        unconfirmed,
        refused,
        epoch_changed: sync.is_some_and(|s| s.epoch_changed),
        error: sync.and_then(|s| {
            s.error
                .clone()
                .or_else(|| s.removed.clone())
                .or_else(|| (!s.compacted.is_empty()).then(|| apply::COMPACTED.to_owned()))
        }),
    }
}

/// The longest an admin's SDK waits before it writes a merge rotation
/// (RFC 0008, "Two removals that rotate the key at once", step 5).
const MERGE_DELAY: std::time::Duration = std::time::Duration::from_secs(60);

/// How long a device of the performer's account holds a provisional shred
/// before it finalizes it: 7 days (RFC 0008, "A provisional erasure in a
/// space with one account").
const FINALIZE_AFTER: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// How long after a `too_early` refusal the SDK pushes the finalize again:
/// an hour, since the device cannot read the relay's clock (pm, NOC-234).
const TOO_EARLY_RETRY: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// How long `Account::remove_member` waits for a newer account key the
/// account space records but has not handed this device yet (NOC-938).
const ACCOUNT_KEY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long after its first `AccountKeyNotTaken` for a member
/// `Account::remove_member` refuses it with `RemovalOverdue` instead:
/// 2 minutes (NOC-938).
pub(crate) const REMOVAL_OVERDUE: std::time::Duration = std::time::Duration::from_secs(2 * 60);

/// What a database that syncs keeps of its relay.
pub(crate) struct SyncState {
    pub(crate) connection: Connection,
    pub(crate) epoch_changed: bool,
    pub(crate) error: Option<String>,
    /// The relay epoch the positions in the log belong to.
    pub(crate) epoch: Option<[u8; 16]>,
    /// The cursor of each space: the highest relay position folded, with
    /// every position below it.
    pub(crate) cursors: BTreeMap<CoreSpaceId, u64>,
    /// The spaces the relay said this member may no longer read, until it
    /// says the member was added to them again.
    pub(crate) stopped: BTreeSet<CoreSpaceId>,
    /// The stopped spaces whose unconfirmed changes are pushed once more:
    /// the relay confirms those it holds as duplicates, such as a leave
    /// whose answer was lost, and refuses the rest (RFC 0007, "Push": a
    /// push is idempotent; NOC-276). A space leaves this set once that
    /// push is done.
    pub(crate) flush: BTreeSet<CoreSpaceId>,
    /// The code the relay last stopped a space with, `not_member` or
    /// `removed_member`.
    pub(crate) removed: Option<String>,
    /// The spaces the relay answered with `compacted`: their cursor points
    /// before a range the relay moved into the archive, which this SDK
    /// cannot fetch (RFC 0007, "The errors"). The database neither pulls,
    /// pushes nor subscribes to them again until it is opened again; their
    /// cursor stays, and nothing of the range is folded (NOC-630).
    pub(crate) compacted: BTreeSet<CoreSpaceId>,
    /// The spaces whose subscription in this connection caught up with
    /// the relay's head. From then on the relay answers a removal from
    /// the space with `removed_member`; before, with `not_member` (RFC
    /// 0007, "Subscribe").
    pub(crate) live: BTreeSet<CoreSpaceId>,
    /// The relay head of each space, the highest position the relay told
    /// the member of in this epoch.
    pub(crate) heads: BTreeMap<CoreSpaceId, u64>,
    /// The spaces whose cursor reached the relay's head once in this
    /// epoch, since the database opened: their initial sync is complete.
    pub(crate) pulled: BTreeSet<CoreSpaceId>,
    /// How many changes syncing folded that the log did not hold.
    pub(crate) folds: u64,
    /// The changes the relay refused, per space, each with whether the
    /// member's fold rejected it since: one folded again is pushed once
    /// more (RFC 0008, "How the relay applies the rules").
    pub(crate) refused: BTreeMap<CoreSpaceId, BTreeMap<CoreChangeId, bool>>,
    /// The person-key records this member wrote that wait to be put, per
    /// space (`person_keys`).
    pub(crate) puts: BTreeMap<CoreSpaceId, Vec<Record>>,
    /// When this admin writes the merge rotation of each space whose
    /// current generation is exposed, unless the exposure ends first
    /// (`merge`; RFC 0008, "Two removals that rotate the key at once",
    /// step 5).
    pub(crate) merges: BTreeMap<CoreSpaceId, time::Instant>,
    /// The longest delay before a merge rotation: a minute, which the
    /// tests change (`set_merge_delay`).
    pub(crate) merge_delay: std::time::Duration,
    /// Whether the delay is the deadline itself rather than the longest
    /// of a random draw: only a test sets it (`set_merge_delay`), so that
    /// a delay it sets holds exactly (NOC-284).
    #[cfg(test)]
    pub(crate) merge_exact: bool,
    /// How many times the relay welcomed a session, which a test counts
    /// to see that the connection stayed.
    #[cfg(test)]
    pub(crate) welcomes: u64,
    /// The largest message this member sent the relay, in bytes, which a
    /// test holds to RFC 0007's limit (NOC-1025).
    #[cfg(test)]
    pub(crate) largest_sent: usize,
    /// The largest message the relay sent this member, in bytes.
    #[cfg(test)]
    pub(crate) largest_received: usize,
    /// How long a session waits without a message before it sends `ping`,
    /// when a test sets it longer than `session::IDLE` (NOC-1057), so that
    /// the ping does not start a sync round the test waits for.
    #[cfg(test)]
    pub(crate) idle: Option<std::time::Duration>,
    /// The lines the loop wrote, or would have written, to stderr
    /// (`trace`; NOC-1060), without their prefix.
    #[cfg(test)]
    pub(crate) trace: Vec<String>,
    /// The number of this database's sync loop in the process (`trace`).
    pub(crate) loop_id: u64,
    /// How long this device holds a provisional shred before an admin of
    /// the performer's account finalizes it: 7 days, which the tests
    /// change (`finalize`; RFC 0008, "A provisional erasure in a space
    /// with one account").
    pub(crate) finalize_after: std::time::Duration,
    /// How long after a `too_early` refusal the finalize is pushed again:
    /// an hour, which the tests change (pm, NOC-234).
    pub(crate) too_early_retry: std::time::Duration,
    /// How long `Account::remove_member` waits for the sync to bring a
    /// newer account key this device has not taken: 10 s, which the tests
    /// change (NOC-938).
    pub(crate) account_key_wait: std::time::Duration,
    /// [`REMOVAL_OVERDUE`], which the tests change (NOC-938).
    pub(crate) removal_overdue: std::time::Duration,
    /// When each space whose finalize the relay refused as `too_early` is
    /// pushed again (`finalize`).
    pub(crate) retries: BTreeMap<CoreSpaceId, time::Instant>,
    /// Tells the sync thread that the database wrote; dropped with the
    /// database, which ends the thread.
    wake: watch::Sender<()>,
    /// Tells the sync thread that the network came back
    /// ([`SyncReport::network_returned`]).
    back: watch::Sender<()>,
    /// The longest wait between two attempts: 5 s in a browser and for a
    /// page of a Tauri app, a few minutes elsewhere (`run`; NOC-757).
    pub(crate) longest: std::time::Duration,
    /// Whether the app paused syncing, which the sync thread watches.
    pub(crate) pause: watch::Sender<bool>,
    /// Set by a pause, cleared only by the sync thread once it dropped the
    /// connection and the app resumed: a session open when the app paused
    /// sends and records nothing more, even after an immediate resume.
    pub(crate) halted: bool,
    /// The pairing mailbox's messages and what the relay sent of it
    /// (`crate::mailbox`; RFC 0019).
    pub(crate) mailbox: crate::mailbox::State,
}

impl SyncState {
    fn new(
        wake: watch::Sender<()>,
        back: watch::Sender<()>,
        pause: watch::Sender<bool>,
    ) -> SyncState {
        SyncState {
            connection: Connection::Connecting,
            epoch_changed: false,
            error: None,
            epoch: None,
            cursors: BTreeMap::new(),
            stopped: BTreeSet::new(),
            flush: BTreeSet::new(),
            removed: None,
            compacted: BTreeSet::new(),
            live: BTreeSet::new(),
            heads: BTreeMap::new(),
            pulled: BTreeSet::new(),
            folds: 0,
            refused: BTreeMap::new(),
            puts: BTreeMap::new(),
            merges: BTreeMap::new(),
            merge_delay: MERGE_DELAY,
            #[cfg(test)]
            merge_exact: false,
            #[cfg(test)]
            welcomes: 0,
            #[cfg(test)]
            largest_sent: 0,
            #[cfg(test)]
            largest_received: 0,
            #[cfg(test)]
            idle: None,
            #[cfg(test)]
            trace: Vec::new(),
            loop_id: 0,
            finalize_after: FINALIZE_AFTER,
            too_early_retry: TOO_EARLY_RETRY,
            account_key_wait: ACCOUNT_KEY_WAIT,
            removal_overdue: REMOVAL_OVERDUE,
            retries: BTreeMap::new(),
            wake,
            back,
            longest: run::LONGEST,
            pause,
            halted: false,
            mailbox: crate::mailbox::State::new(),
        }
    }

    /// Whether the app paused syncing.
    pub(crate) fn paused(&self) -> bool {
        *self.pause.borrow()
    }
}

/// Whether the relay said this member may no longer read `space` (RFC
/// 0007, `not_member` and `removed_member`): the member was removed, even
/// where its copy has not folded the removal, which the relay does not
/// serve it.
pub(crate) fn stopped(inner: &Inner, space: CoreSpaceId) -> bool {
    inner
        .sync
        .as_ref()
        .is_some_and(|sync| sync.stopped.contains(&space))
}

/// How far `space` is synced (RFC 0009, "Sync and status"): whether its
/// initial sync is complete, and how many relay positions the member heard
/// of but has not folded. Without a relay, `false` and 0.
pub(crate) fn progress(inner: &Inner, space: CoreSpaceId) -> (bool, u64) {
    let Some(sync) = inner.sync.as_ref() else {
        return (false, 0);
    };
    let cursor = sync.cursors.get(&space).copied().unwrap_or(0);
    let head = sync.heads.get(&space).copied().unwrap_or(0);
    (sync.pulled.contains(&space), head.saturating_sub(cursor))
}

/// The code of a relay's refusal as the SDK shows it: one RFC 0007 lists,
/// or `unknown_error` (NOC-188).
pub(crate) fn mapped_code(code: &str) -> String {
    wire::mapped_code(code)
}

/// The code of a refusal the log records, as the status shows it: the
/// reason the SDK records for a genesis it could not get admitted
/// (`session::admission`), or the relay's code as [`mapped_code`] maps it.
/// A relay's code passes [`mapped_code`] before the log records it, so a
/// relay cannot put one of the SDK's reasons there.
pub(crate) fn refusal_code(code: &str) -> String {
    match session::admission::REASONS
        .iter()
        .find(|reason| **reason == code)
    {
        Some(reason) => (*reason).to_owned(),
        None => mapped_code(code),
    }
}

/// Tells the sync thread, if there is one, and the followers of the sync
/// status that the database wrote.
pub(crate) fn wake(inner: &Inner) {
    // A write wakes syncing once it is committed (NOC-1080).
    if inner.writing {
        inner.wake_after_commit.set(true);
        return;
    }
    if let Some(sync) = &inner.sync {
        sync.wake.send_replace(());
    }
    inner.status.notify();
}

#[cfg(all(test, not(target_arch = "wasm32")))]
impl Inner {
    /// How many changes syncing folded that the log did not hold.
    pub(crate) fn sync_folds(&self) -> u64 {
        self.sync.as_ref().map_or(0, |s| s.folds)
    }

    /// Sets how long a session waits without a message before it sends
    /// `ping`, from its next wait on.
    pub(crate) fn set_sync_idle(&mut self, idle: std::time::Duration) {
        if let Some(sync) = self.sync.as_mut() {
            sync.idle = Some(idle);
        }
    }

    /// Whether the subscription to `space` caught up in this connection.
    pub(crate) fn sync_live(&self, space: CoreSpaceId) -> bool {
        self.sync.as_ref().is_some_and(|s| s.live.contains(&space))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) mod tests;
