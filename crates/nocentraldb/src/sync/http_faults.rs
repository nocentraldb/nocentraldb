//! A test's hold on the parts of stored files the SDK puts (`http::put_part`),
//! by the port of the part's URL, so that each test's relay has its own:
//! a put can be held until the test lets it go, fail, or fail a number of
//! times, and every put is recorded with whether it went through.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use super::http::Failed;

/// What a put to a port does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// It goes through.
    Pass,
    /// It waits while the mode stays `Hold`, then goes through.
    Hold,
    /// It fails as a server would with 500.
    Fail,
    /// The next `n` puts fail, then they go through.
    FailNext(usize),
}

#[derive(Default)]
struct Port {
    mode: Option<Mode>,
    held: usize,
    puts: Vec<(String, bool)>,
}

static PORTS: Mutex<BTreeMap<u16, Port>> = Mutex::new(BTreeMap::new());

fn ports() -> std::sync::MutexGuard<'static, BTreeMap<u16, Port>> {
    PORTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn port(url: &str) -> Option<u16> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split('/').next()?;
    authority.rsplit_once(':')?.1.parse().ok()
}

/// Sets what puts to `port` do from now on.
pub(crate) fn set(port: u16, mode: Mode) {
    ports().entry(port).or_default().mode = Some(mode);
}

/// How many puts to `port` were held so far.
pub(crate) fn held(port: u16) -> usize {
    ports().get(&port).map_or(0, |p| p.held)
}

/// Every put to `port`, by URL, and whether it went through.
pub(crate) fn puts(port: u16) -> Vec<(String, bool)> {
    ports().get(&port).map_or_else(Vec::new, |p| p.puts.clone())
}

/// What the put to `url` does before it is sent: `Some` with its result
/// when it fails here, `None` when it goes on.
pub(crate) async fn before(url: &str) -> Option<Result<(), Failed>> {
    let port = port(url)?;
    let mut counted = false;
    loop {
        {
            let mut ports = ports();
            let entry = ports.entry(port).or_default();
            match entry.mode {
                Some(Mode::Hold) => {
                    if !counted {
                        entry.held += 1;
                        counted = true;
                    }
                }
                Some(Mode::Fail) if !counted => {
                    entry.puts.push((url.to_owned(), false));
                    return Some(Err(Failed::Status(500)));
                }
                Some(Mode::FailNext(n)) if n > 0 && !counted => {
                    entry.mode = Some(Mode::FailNext(n - 1));
                    entry.puts.push((url.to_owned(), false));
                    return Some(Err(Failed::Status(500)));
                }
                _ => return None,
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Records the put to `url` and whether it went through.
pub(crate) fn record(url: &str, went: bool) {
    if let Some(port) = port(url) {
        ports()
            .entry(port)
            .or_default()
            .puts
            .push((url.to_owned(), went));
    }
}
