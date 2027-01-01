//! How long a part of a stored file may take to go up, and on which URL it
//! may start. A later part of a round whose presigned URL has too little
//! left, counted on the monotonic clock from when the URLs came, waits for
//! the next round, which asks for fresh URLs (NOC-1017; natively too,
//! NOC-1106). Once started, a part goes on as long as it makes progress,
//! natively and in a browser; [`time_for`], the time a part would have
//! where a put had one time for the whole request, no client reads now.

use std::time::Duration;

/// What a part's URL keeps after its put should end, for the request to
/// reach S3 in time.
pub(super) const MARGIN: Duration = Duration::from_secs(30);

/// The least time a URL must have left for a later part of a round to
/// start on it.
pub(super) const LEAST: Duration = Duration::from_secs(2 * 60);

/// A part's time when its URL says nothing of its lifetime, as the local
/// relay's own URLs do.
pub(super) const UNKNOWN: Duration = Duration::from_secs(5 * 60);

/// The longest a part of a stored file may go without progress once it
/// is connected, natively: each of its writes, its flush and the wait for
/// its answer (NOC-1106). Five minutes, as a browser's part has between
/// two of its upload events (`http_browser::PART_IDLE`, NOC-1017); a
/// constant of its own, since the tests shorten the two differently. The
/// system takes the first megabytes of a part into the socket's buffer at
/// once and wakes a writer only once about a third of it drained, and the
/// answer comes only after the rest drained, so on a slow line a step waits
/// minutes while bytes still move (pm, 2026-12-31). The tests shorten it, above the
/// short idle of every other request.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::sync) const PART_IDLE: Duration = if cfg!(test) {
    Duration::from_secs(10)
} else {
    Duration::from_secs(5 * 60)
};

/// The shortest time a part that starts gets.
pub(super) const SHORTEST: Duration = Duration::from_secs(30);

/// How long `url` is valid from when it was issued: the `X-Amz-Expires`
/// of a presigned S3 URL, in seconds. Only the lifetime is read, never
/// the `X-Amz-Date` against the device's clock (pm, 2026-12-30). `None`
/// when it has none, or one that does not read as seconds.
pub(in crate::sync) fn valid_for(url: &str) -> Option<Duration> {
    let (_, query) = url.split_once('?')?;
    let query = query.split('#').next().unwrap_or(query);
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("X-Amz-Expires="))
        .and_then(|secs| secs.parse::<u64>().ok())
        .map(Duration::from_secs)
}

/// Whether a part may start on a URL valid for `valid` that came `aged`
/// ago: the first part of a round always starts, so that a round on short
/// URLs never ends without a put; a later one only with [`LEAST`] left.
pub(in crate::sync) fn may_start(valid: Option<Duration>, aged: Duration, first: bool) -> bool {
    first || valid.is_none_or(|valid| valid.saturating_sub(aged) >= LEAST)
}

/// The time a part that starts on a URL valid for `valid` that came
/// `aged` ago may take: what the URL has left, less [`MARGIN`], at least
/// [`SHORTEST`]; [`UNKNOWN`] when the URL tells nothing.
pub(in crate::sync) fn time_for(valid: Option<Duration>, aged: Duration) -> Duration {
    match valid {
        Some(valid) => valid
            .saturating_sub(aged)
            .saturating_sub(MARGIN)
            .max(SHORTEST),
        None => UNKNOWN,
    }
}

#[cfg(test)]
#[path = "part_time_tests.rs"]
mod tests;
