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
    /// A put held until then goes through; every new one waits while the
    /// mode stays `HoldNew` (NOC-1110).
    HoldNew,
    /// It fails as a server would with 500.
    Fail,
    /// The next `n` puts fail, then they go through.
    FailNext(usize),
    /// The next `n` puts carry a wrong checksum, for the storage to refuse.
    BadChecksum(usize),
}

/// What a download from a port does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Get {
    /// It goes through.
    Pass,
    /// It answers this status.
    Status(u16),
    /// It answers another length than the range names.
    Short,
    /// The next one breaks after this many bytes, then they go through.
    BreakOnce(usize),
    /// It waits while the mode stays `Hold`, then goes on.
    Hold,
}

#[derive(Default)]
struct Port {
    mode: Option<Mode>,
    get: Option<Get>,
    held: usize,
    puts: Vec<(String, bool)>,
    /// The status of each put the storage refused.
    refused: Vec<u16>,
    gets: Vec<u64>,
}

static PORTS: Mutex<BTreeMap<u16, Port>> = Mutex::new(BTreeMap::new());

fn ports() -> std::sync::MutexGuard<'static, BTreeMap<u16, Port>> {
    PORTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The port a URL names, or its scheme's: 443 for `https`, 80 for
/// `http`, as a deployed storage's URLs name none.
fn port(url: &str) -> Option<u16> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split('/').next()?;
    match authority.rsplit_once(':') {
        Some((_, port)) => port.parse().ok(),
        None if scheme == "https" => Some(443),
        None if scheme == "http" => Some(80),
        None => None,
    }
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
    // Whether this put was held by `HoldNew`, not before it.
    let mut held_new = false;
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
                Some(Mode::HoldNew) if !counted => {
                    entry.held += 1;
                    (counted, held_new) = (true, true);
                }
                Some(Mode::HoldNew) if held_new => {}
                Some(Mode::Fail) if !counted => {
                    entry.puts.push((url.to_owned(), false));
                    return Some(Err(Failed::Status(500)));
                }
                // A put held until then fails too: it is among the next.
                Some(Mode::FailNext(n)) if n > 0 => {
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

/// The status of each put to `port` the storage refused.
pub(crate) fn refused(port: u16) -> Vec<u16> {
    ports()
        .get(&port)
        .map_or_else(Vec::new, |p| p.refused.clone())
}

/// Whether the put to `url` carries a wrong checksum.
pub(crate) fn bad_checksum(url: &str) -> bool {
    let Some(port) = port(url) else {
        return false;
    };
    let mut ports = ports();
    let entry = ports.entry(port).or_default();
    match entry.mode {
        Some(Mode::BadChecksum(n)) if n > 0 => {
            entry.mode = Some(Mode::BadChecksum(n - 1));
            true
        }
        _ => false,
    }
}

/// Records the status of the put to `url` the storage refused.
pub(crate) fn record_refused(url: &str, status: u16) {
    if let Some(port) = port(url) {
        ports().entry(port).or_default().refused.push(status);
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

/// Forgets what a test set for `port`: a port the system hands out again
/// must not carry the holds of the test that had it before.
pub(crate) fn forget(port: u16) {
    ports().remove(&port);
}

/// Sets what downloads from `port` do from now on.
pub(crate) fn set_get(port: u16, get: Get) {
    ports().entry(port).or_default().get = Some(get);
}

/// Where each download from `port` started, in sealed bytes.
pub(crate) fn gets(port: u16) -> Vec<u64> {
    ports().get(&port).map_or_else(Vec::new, |p| p.gets.clone())
}

/// Waits while downloads from the port of `url` are held.
pub(crate) async fn hold_get(url: &str) {
    let Some(port) = port(url) else { return };
    while ports().get(&port).and_then(|p| p.get) == Some(Get::Hold) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// What the download from `url`, from byte `from`, does before it is sent:
/// `Err` with its failure when it fails here, `Ok` with how many bytes it
/// gives before it breaks, if it does.
pub(crate) fn before_get(url: &str, from: u64) -> Result<Option<usize>, Failed> {
    let Some(port) = port(url) else {
        return Ok(None);
    };
    let mut ports = ports();
    let entry = ports.entry(port).or_default();
    entry.gets.push(from);
    match entry.get {
        Some(Get::Status(status)) => Err(Failed::Status(status)),
        Some(Get::Short) => Err(Failed::Size),
        Some(Get::BreakOnce(after)) => {
            entry.get = Some(Get::Pass);
            Ok(Some(after))
        }
        Some(Get::Pass | Get::Hold) | None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::{Get, Mode, before_get, forget, set, set_get};

    #[test]
    fn a_port_handed_out_again_carries_no_earlier_hold() {
        let port = 1;
        set(port, Mode::Fail);
        set_get(port, Get::Short);
        forget(port);
        let url = format!("http://127.0.0.1:{port}/file");
        assert!(before_get(&url, 0).unwrap().is_none());
    }
}
