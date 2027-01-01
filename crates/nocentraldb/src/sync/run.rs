//! The sync loop: one connection at a time, reconnected with
//! exponential backoff and jitter while the relay is unreachable or in
//! trouble (RFC 0007, "Liveness" and "Island mode"). The backoff starts
//! over only after a session synced every space once, it waits at least
//! the retry-after of `rate_limited`, and a local write does not cut it
//! short. It waits at most 5 s in a browser and for a page of a Tauri app,
//! and up to a few minutes elsewhere; when the network returns, the wait
//! ends after 0–1 s of jitter and the backoff starts over (Carsten,
//! 2026-12-02, NOC-757). A pause drops the connection, or the wait, and holds the thread
//! until the app resumes; resuming connects at once. The loop ends when
//! the database is dropped. Each attempt first takes the relay's URL,
//! which the app's function gives anew when it gave one (NOC-496).
//! Natively it runs on a thread of its own, with
//! a tokio runtime of its own; in the browser, on the event loop of the
//! page or worker that opened the database (NOC-175).

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::sync::watch;

use super::session::{End, session};
use super::{Connection, SyncState};
use crate::db::{Inner, lock};
use crate::handle::Shared;
#[cfg(not(target_arch = "wasm32"))]
use crate::handle::Stop;
use crate::relay::Relay;
use crate::texts::part::RELAY_URL_FAILED;

/// The first wait before a reconnect.
pub(crate) const FIRST: Duration = Duration::from_millis(100);

/// The longest wait between two attempts of a native agent or the MCP
/// host: a few minutes (RFC 0007, "Island mode").
pub(crate) const LONGEST: Duration = Duration::from_secs(120);

/// The longest wait between two attempts in a browser and for a page of a
/// Tauri app (Carsten, 2026-12-02, NOC-757).
const LONGEST_FOR_A_PAGE: Duration = Duration::from_secs(5);

/// The longest wait after the network returned: the wait is drawn from 0
/// to this, so that many members do not reconnect in the same second.
const BACK: Duration = Duration::from_secs(1);

/// The longest wait between two attempts of a database a page opened, when
/// `page` holds, or of one in a browser, and of any other.
fn longest(page: bool) -> Duration {
    if page || cfg!(target_arch = "wasm32") {
        LONGEST_FOR_A_PAGE
    } else {
        LONGEST
    }
}

/// Starts syncing the database `inner` with `relay`; `page` says whether
/// a page opened it (`OpenOptions::page`), and `after` how long the first
/// attempt waits (`OpenOptions::connect_after`). Natively, the app's last
/// handle stops the thread and waits for it to end (`crate::handle`).
pub(crate) fn start(inner: &Shared, relay: Relay, page: bool, after: Option<Duration>) {
    let (wake, receiver) = watch::channel(());
    let (back, returned) = watch::channel(());
    let (pause, paused) = watch::channel(false);
    let signals = Signals {
        wake: receiver,
        back: returned,
        pause: paused,
    };
    let longest = longest(page);
    {
        let mut inner = lock(inner);
        let mut sync = SyncState::new(wake, back, pause);
        sync.longest = longest;
        sync.loop_id = super::trace::next_loop();
        inner.sync = Some(sync);
        super::trace::held(&mut inner, "started");
        // The person-key records no relay took yet, also those of before
        // a reopen, wait to be put (NOC-547). Records that cannot be read
        // are left out; the status names their keys as missing elsewhere.
        if let Ok(puts) = super::person_keys::waiting(&inner.view)
            && let Some(sync) = inner.sync.as_mut()
        {
            sync.puts = puts;
        }
        ncdb_core::open_marks::mark("sync.puts");
        super::again::load(&mut inner);
        ncdb_core::open_marks::mark("sync.refused");
        // An epoch or cursor that cannot be read is left out: the first
        // `welcome` then forgets the positions and pulls from 0.
        let _ = super::apply::load(&mut inner);
        ncdb_core::open_marks::mark("sync.cursors");
    }
    let db = Arc::downgrade(&**inner);
    #[cfg(not(target_arch = "wasm32"))]
    let id = lock(inner).sync.as_ref().map_or(0, |sync| sync.loop_id);
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(run(db, relay, signals, longest, after));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let started = runtime.map(|runtime| {
            std::thread::Builder::new()
                .name("nocentraldb-sync".into())
                .spawn(move || {
                    // A stop drops the loop where it waits, which is never
                    // while it holds the database: each step takes it and
                    // lets go of it without waiting in between.
                    let why = runtime.block_on(async {
                        tokio::select! {
                            () = run(db, relay, signals, longest, after) => "the database is gone",
                            _ = stopped => "the database closed",
                        }
                    });
                    super::trace::write(&format!("loop {id} stopped: {why}"));
                    // Work the runtime still runs, such as a name lookup
                    // on its blocking pool, holds nothing of the database
                    // and is not waited for.
                    runtime.shutdown_background();
                })
        });
        match started {
            Ok(Ok(thread)) => inner.stops_with(Stop { stop, thread }),
            _ => set(inner, Connection::Offline, Some("unavailable".into())),
        }
    }
}

/// Records the state of the connection; a paused database stays
/// `Paused`.
fn set(inner: &Mutex<Inner>, connection: Connection, error: Option<String>) {
    let mut inner = lock(inner);
    if let Some(sync) = inner.sync.as_mut() {
        if !sync.paused() {
            sync.connection = connection;
        }
        // Connecting, offline or paused, no subscription is live.
        sync.live.clear();
        if error.is_some() {
            sync.error = error;
        }
    }
    // Nor does a move wait for a copy of its stored files (NOC-954).
    crate::file_copies::end_all(&mut inner);
    crate::file_adds::end_all(&mut inner);
    inner.status.notify();
}

/// What the sync thread watches: a local write, the network returning,
/// and a pause.
struct Signals {
    wake: watch::Receiver<()>,
    back: watch::Receiver<()>,
    pause: watch::Receiver<bool>,
}

async fn run(
    db: Weak<Mutex<Inner>>,
    relay: Relay,
    signals: Signals,
    longest: Duration,
    after: Option<Duration>,
) {
    let Signals {
        mut wake,
        mut back,
        mut pause,
    } = signals;
    if let Some(after) = after {
        // A tab that took the database over while its page was hidden
        // gives it up again once its calls are answered, usually long
        // before this (NOC-1063). The network returning, which the SDK
        // also reports when the page becomes visible, ends the wait, as a
        // pause does; the loop then waits for a resume as always.
        let Some(inner) = db.upgrade() else { return };
        set(&inner, Connection::Connecting, None);
        drop(inner);
        super::trace::of(&db, "connect after");
        if let Slept::Dropped = sleep(after, &db, &mut wake, &mut back, &mut pause).await {
            return;
        }
    }
    let mut delay = FIRST;
    loop {
        if !resumed(&db, &mut pause).await {
            return;
        }
        let Some(inner) = db.upgrade() else { return };
        set(&inner, Connection::Connecting, None);
        drop(inner);
        super::trace::of(&db, "connect");
        let end = tokio::select! {
            end = attempt(&db, &relay, &mut wake) => end,
            () = halted(&db, &mut pause) => End::Paused,
        };
        let (progress, retry_after) = match end {
            End::Dropped => return,
            End::Paused => {
                super::trace::of(&db, "paused");
                delay = FIRST;
                continue;
            }
            End::Lost {
                progress,
                retry_after,
            } => (progress, retry_after),
        };
        let Some(inner) = db.upgrade() else { return };
        set(&inner, Connection::Offline, None);
        drop(inner);
        if progress {
            delay = FIRST;
            // The network that returned while the session was up made
            // no difference to it.
            back.mark_unchanged();
        }
        let wait = jitter(delay).max(retry_after.unwrap_or_default());
        let mut slept = sleep(wait, &db, &mut wake, &mut back, &mut pause).await;
        if let Slept::Back = slept {
            delay = FIRST;
            let wait = BACK.mul_f64(fraction());
            slept = sleep(wait, &db, &mut wake, &mut back, &mut pause).await;
            if let Slept::Back | Slept::Elapsed = slept {
                continue;
            }
        }
        match slept {
            Slept::Dropped => return,
            Slept::Paused => {
                delay = FIRST;
                continue;
            }
            Slept::Back | Slept::Elapsed => {}
        }
        delay = (delay * 2).min(longest);
    }
}

/// One attempt to sync: the URL to connect with, then a session with the
/// relay there. When the app's relay function fails, gives no relay URL or
/// gives none within 30 s (`Relay::url`), the attempt ends as a lost
/// connection with `relay_url_failed`, and the loop calls the function
/// again after the backoff (NOC-496, NOC-572).
async fn attempt(db: &Weak<Mutex<Inner>>, relay: &Relay, wake: &mut watch::Receiver<()>) -> End {
    let Some(url) = relay.url().await else {
        let Some(inner) = db.upgrade() else {
            return End::Dropped;
        };
        set(&inner, Connection::Offline, Some(RELAY_URL_FAILED.into()));
        return End::Lost {
            progress: false,
            retry_after: None,
        };
    };
    session(db, &url, wake).await
}

/// Waits while the app has paused syncing, then lifts the halt of the
/// session it dropped, so the next one may sync. Returns `false` when the
/// database was dropped meanwhile.
async fn resumed(db: &Weak<Mutex<Inner>>, pause: &mut watch::Receiver<bool>) -> bool {
    loop {
        pause.borrow_and_update();
        {
            let Some(inner) = db.upgrade() else {
                return false;
            };
            let mut inner = lock(&inner);
            let Some(sync) = inner.sync.as_mut() else {
                return false;
            };
            if !sync.paused() {
                sync.halted = false;
                return true;
            }
        }
        if pause.changed().await.is_err() {
            return false;
        }
    }
}

/// Resolves when the app has paused syncing since the session opened,
/// even if it resumed since; never, once the database was dropped, which
/// the session notices on its own.
async fn halted(db: &Weak<Mutex<Inner>>, pause: &mut watch::Receiver<bool>) {
    loop {
        pause.borrow_and_update();
        let halted = db
            .upgrade()
            .is_some_and(|inner| lock(&inner).sync.as_ref().is_some_and(|s| s.halted));
        if halted {
            return;
        }
        if pause.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// How a wait between two attempts ended.
enum Slept {
    Elapsed,
    /// The network returned.
    Back,
    Paused,
    Dropped,
}

/// Sleeps for `wait`; a local write does not cut it short, the network
/// returning and a pause do.
async fn sleep(
    wait: Duration,
    db: &Weak<Mutex<Inner>>,
    wake: &mut watch::Receiver<()>,
    back: &mut watch::Receiver<()>,
    pause: &mut watch::Receiver<bool>,
) -> Slept {
    let sleep = super::time::sleep(wait);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            () = &mut sleep => return Slept::Elapsed,
            changed = wake.changed() => if changed.is_err() { return Slept::Dropped },
            changed = back.changed() => match changed {
                Ok(()) => return Slept::Back,
                Err(_) => return Slept::Dropped,
            },
            () = halted(db, pause) => return Slept::Paused,
        }
    }
}

/// Half to all of `delay`, drawn at random, so that many members do not
/// reconnect in the same second.
fn jitter(delay: Duration) -> Duration {
    delay.mul_f64(0.5 + fraction() / 2.0)
}

/// A fraction from 0 to 1, drawn at random; 1 when no random byte can be
/// drawn.
fn fraction() -> f64 {
    let mut byte = [0u8; 1];
    match getrandom::fill(&mut byte) {
        Ok(()) => f64::from(byte[0]) / 255.0,
        Err(_) => 1.0,
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
