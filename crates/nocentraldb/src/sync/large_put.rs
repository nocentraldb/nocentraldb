//! A part of an `add` above a browser's cache limit, put as the push puts
//! one (RFC 0022, "Large files in a browser"; NOC-1084): to its presigned
//! URL with its checksum, with the time the URL has left where a put waits
//! that long for its answer, as in a browser (NOC-1017).

use super::session::files::part_time;
use super::time::Instant;

/// Puts `part`, whose SHA-256 in base64 is `checksum`, to `url`, which
/// came at `issued`; whether it went up.
pub(crate) async fn put_part(url: &str, part: &[u8], checksum: &str, issued: Instant) -> bool {
    let time = part_time::time_for(part_time::valid_for(url), issued.elapsed());
    super::http::put_part(url, part, checksum, time)
        .await
        .is_ok()
}

/// Whether a part may start on `url`, which came at `issued`: a URL with
/// too little time left is asked for again first.
pub(crate) fn fresh(url: &str, issued: Instant) -> bool {
    part_time::may_start(part_time::valid_for(url), issued.elapsed(), false)
}
