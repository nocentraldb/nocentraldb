//! The upload and download URLs of large changes (RFC 0007, "Large
//! changes"), served over plain HTTP/1.1 by the same listener as the
//! WebSocket protocol (NOC-208): the head of each request on a new
//! connection is read first, and a request that asks for a WebSocket
//! upgrade goes on to the WebSocket handshake, head and all.
//!
//! - `PUT /uploads/<token>` takes the frame of an upload once, while its
//!   URL is valid, with exactly the declared size as `Content-Length`. A
//!   `Content-Length` above the largest frame is refused before any of the
//!   body is read.
//! - `GET /frames/<token>` serves an entry's frame while its token is
//!   valid.
//! - `PUT /parts/<token>` takes a part of a stored file (RFC 0007, "Stored
//!   files") while its URL is valid: exactly the part's size as
//!   `Content-Length`, bytes whose SHA-256 hash is the part's, and, when it
//!   carries `x-amz-checksum-sha256`, that hash in standard base64, the
//!   header a member sends to every relay because S3 requires it.
//! - `GET /files/<token>` serves a committed file while its token is
//!   valid: whole, or from a `Range: bytes=<first>-[<last>]` as `206` with
//!   `Content-Range`; a range that starts at or past the end is `416`.
//!
//! A token is 32 random bytes in hex. Each connection serves one request
//! and closes. Every check goes through the relay core.
//!
//! Every URL answers CORS for any origin (RFC 0007, "Large changes" and
//! "Stored files"; Carsten, 2026-11-12, NOC-245), so an app in a browser
//! reaches them with `fetch()`: every answer allows any origin to read it,
//! with `Content-Range`, and `OPTIONS` on each path answers the browser's
//! preflight, a part's with its checksum header and a file's with `Range`. A URL is a
//! one-time capability and carries no cookie, so no origin gains anything
//! by it.

use std::sync::Arc;
use std::time::Duration;

use ncdb_relay::store::file::FileTokenUrls;
use ncdb_relay::store::{Token, TokenUrls};
use ncdb_relay::{FilePut, Filled, Relay};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::Instant;

use crate::MAX_FRAME;
use crate::connection::{Shared, blocking};
use crate::prefixed::Prefixed;

/// The longest request head the server reads.
const MAX_HEAD: usize = 8 * 1024;

/// The most headers a request head may carry.
const MAX_HEADERS: usize = 32;

/// The path of an upload URL, before its token.
pub(crate) const UPLOADS: &str = "/uploads/";

/// The path of a download URL, before its token.
pub(crate) const FRAMES: &str = "/frames/";

/// The path of a stored file's part URL, before its token.
pub(crate) const PARTS: &str = "/parts/";

/// The path of a stored file's URL, before its token.
pub(crate) const FILES: &str = "/files/";

/// The header that carries a part's SHA-256 hash in standard base64.
const CHECKSUM: &str = "x-amz-checksum-sha256";

/// How long a browser may keep the answer to a preflight: ten minutes.
const PREFLIGHT_MAX_AGE: u32 = 600;

/// A token in hex, as a URL carries it.
pub(crate) fn hex(token: &Token) -> String {
    token.0.iter().map(|b| format!("{b:02x}")).collect()
}

/// The token of a URL's last path segment: 64 lowercase hex digits.
fn token(hex: &str) -> Option<Token> {
    let hex = hex.as_bytes();
    if hex.len() != 64 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut token = [0u8; 32];
    for (i, byte) in token.iter_mut().enumerate() {
        *byte = digit(hex[2 * i])? << 4 | digit(hex[2 * i + 1])?;
    }
    Some(Token(token))
}

/// What a request head asks for.
enum Head {
    /// A WebSocket upgrade.
    Upgrade,
    /// `PUT /uploads/<token>`, with its `Content-Length`, if it has one.
    Put(Option<Token>, Option<u64>),
    /// `GET /frames/<token>`.
    Get(Option<Token>),
    /// `PUT /parts/<token>`, with its `Content-Length` and checksum header,
    /// if it has them.
    PutPart(Option<Token>, Option<u64>, Option<String>),
    /// `GET /files/<token>`, with its `Range` header, if it has one.
    GetFile(Option<Token>, Option<String>),
    /// `OPTIONS` on a URL the server serves: the browser's CORS preflight,
    /// with the method and the headers the URL takes; `None` for another
    /// path.
    Preflight(Option<(&'static str, &'static str)>),
    /// Anything else.
    Other,
}

/// Reads the head of the first request on `stream`. A WebSocket upgrade
/// comes back with every byte read so far in front of the stream; any
/// other request is served here, and the connection closes.
pub(crate) async fn route<S: TokenUrls + FileTokenUrls + 'static>(
    mut stream: TcpStream,
    shared: &Arc<Shared<S>>,
) -> Option<Prefixed> {
    let deadline = Instant::now() + shared.handshake_timeout;
    let mut buf = Vec::with_capacity(1024);
    let (head, len) = loop {
        if let Some(parsed) = parse(&buf) {
            break parsed?;
        }
        if buf.len() >= MAX_HEAD {
            return None;
        }
        let mut chunk = [0u8; 1024];
        let read = tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await;
        match read {
            Ok(Ok(n)) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return None,
        }
    };
    let (status, body) = match head {
        Head::Upgrade => return Some(Prefixed::new(buf, stream)),
        Head::Preflight(Some((method, headers))) => {
            preflight(stream, shared, method, headers).await;
            return None;
        }
        Head::Put(Some(token), length) => {
            let rest = buf.split_off(len);
            put(&mut stream, shared, token, length, rest).await
        }
        Head::Get(Some(token)) => get(shared.relay.clone(), token).await,
        Head::PutPart(Some(token), length, checksum) => {
            let rest = buf.split_off(len);
            let head = (token, length, checksum);
            (put_part(&mut stream, shared, head, rest).await, Vec::new())
        }
        Head::GetFile(Some(token), range) => {
            let (status, body, range) = get_file(shared.relay.clone(), token, range).await;
            let extra = range.map(|range| format!("Content-Range: {range}\r\n"));
            respond_with(stream, shared, status, body, extra.as_deref().unwrap_or("")).await;
            return None;
        }
        Head::Put(None, _)
        | Head::Get(None)
        | Head::PutPart(None, ..)
        | Head::GetFile(None, _)
        | Head::Preflight(None)
        | Head::Other => (404, Vec::new()),
    };
    respond(stream, shared, status, body).await;
    None
}

/// The head in `buf`, and its length, once it is complete: none while it
/// is not, `Some(None)` when it is no HTTP request.
fn parse(buf: &[u8]) -> Option<Option<(Head, usize)>> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    let len = match request.parse(buf) {
        Ok(httparse::Status::Complete(len)) => len,
        Ok(httparse::Status::Partial) => return None,
        Err(_) => return Some(None),
    };
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .and_then(|h| std::str::from_utf8(h.value).ok())
    };
    let upgrade = header("upgrade").is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let length = header("content-length").and_then(|v| v.trim().parse::<u64>().ok());
    let chunked = header("transfer-encoding").is_some();
    let path = request.path.unwrap_or("");
    let head = match request.method {
        _ if upgrade => Head::Upgrade,
        Some("PUT") if path.starts_with(UPLOADS) => {
            let length = if chunked { None } else { length };
            Head::Put(token(&path[UPLOADS.len()..]), length)
        }
        Some("GET") if path.starts_with(FRAMES) => Head::Get(token(&path[FRAMES.len()..])),
        Some("PUT") if path.starts_with(PARTS) => {
            let length = if chunked { None } else { length };
            let checksum = header(CHECKSUM).map(str::to_owned);
            Head::PutPart(token(&path[PARTS.len()..]), length, checksum)
        }
        Some("GET") if path.starts_with(FILES) => {
            let range = header("range").map(str::to_owned);
            Head::GetFile(token(&path[FILES.len()..]), range)
        }
        Some("OPTIONS") => Head::Preflight(preflighted(path)),
        _ => Head::Other,
    };
    Some(Some((head, len)))
}

/// The method and the request headers a URL at `path` takes, for its
/// preflight; `None` for any other path.
fn preflighted(path: &str) -> Option<(&'static str, &'static str)> {
    let paths = [
        (UPLOADS, "PUT", "content-type"),
        (FRAMES, "GET", "content-type"),
        (PARTS, "PUT", "content-type, x-amz-checksum-sha256"),
        (FILES, "GET", "content-type, range"),
    ];
    paths.into_iter().find_map(|(prefix, method, headers)| {
        let hex = path.strip_prefix(prefix)?;
        token(hex).map(|_| (method, headers))
    })
}

/// Answers the browser's preflight of a URL that takes `method`: any
/// origin may send it, with `headers`.
async fn preflight<S>(stream: TcpStream, shared: &Arc<Shared<S>>, method: &str, headers: &str) {
    let head = format!(
        "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: {method}\r\n\
         Access-Control-Allow-Headers: {headers}\r\n\
         Access-Control-Max-Age: {PREFLIGHT_MAX_AGE}\r\nConnection: close\r\n\r\n"
    );
    write_and_close(stream, shared, head.into_bytes(), Vec::new()).await;
}

/// `PUT /uploads/<token>`: the declared size, the body of exactly that
/// length, then the core fills the upload.
async fn put<S: TokenUrls + 'static>(
    stream: &mut TcpStream,
    shared: &Arc<Shared<S>>,
    token: Token,
    length: Option<u64>,
    body: Vec<u8>,
) -> (u16, Vec<u8>) {
    let Some(length) = length else {
        return (411, Vec::new());
    };
    if length > MAX_FRAME as u64 {
        return (413, Vec::new());
    }
    let relay = shared.relay.clone();
    match blocking(async move { relay.upload_size(token).await }).await {
        Ok(Some(size)) if size == length => {}
        Ok(Some(_)) => return (400, Vec::new()),
        Ok(None) => return (404, Vec::new()),
        Err(_) => return (503, Vec::new()),
    }
    let Some(body) = read_body(stream, shared, length as usize, body).await else {
        return (400, Vec::new());
    };
    let relay = shared.relay.clone();
    match blocking(async move { relay.fill_upload(token, body).await }).await {
        Ok(Filled::Stored) => (200, Vec::new()),
        Ok(Filled::NotFound) => (404, Vec::new()),
        Ok(Filled::WrongSize) => (400, Vec::new()),
        Err(_) => (503, Vec::new()),
    }
}

/// `PUT /parts/<token>`: the part's size, its checksum header if it has
/// one, the body of exactly that length, then the core checks its hash and
/// stores it.
async fn put_part<S: FileTokenUrls + 'static>(
    stream: &mut TcpStream,
    shared: &Arc<Shared<S>>,
    (token, length, checksum): (Token, Option<u64>, Option<String>),
    body: Vec<u8>,
) -> u16 {
    let Some(length) = length else {
        return 411;
    };
    let relay = shared.relay.clone();
    let (size, hash) = match blocking(async move { relay.part_takes(token).await }).await {
        Ok(Some(wanted)) => wanted,
        Ok(None) => return 404,
        Err(_) => return 503,
    };
    if length != size {
        return 400;
    }
    if let Some(checksum) = checksum
        && ncdb_relay::wire::from_text(checksum.trim()).as_deref() != Some(&hash[..])
    {
        return 400;
    }
    let Some(body) = read_body(stream, shared, length as usize, body).await else {
        return 400;
    };
    let relay = shared.relay.clone();
    match blocking(async move { relay.put_part(token, body).await }).await {
        Ok(FilePut::Stored) => 200,
        Ok(FilePut::NotFound) => 404,
        Ok(FilePut::WrongSize | FilePut::WrongHash) => 400,
        Err(_) => 503,
    }
}

/// `GET /files/<token>`: the file whole, or the bytes its range names, with
/// the `Content-Range` of a partial answer.
async fn get_file<S: FileTokenUrls + 'static>(
    relay: Arc<Relay<S>>,
    token: Token,
    range: Option<String>,
) -> (u16, Vec<u8>, Option<String>) {
    let bounds = match range.as_deref().map(parse_range) {
        None => None,
        Some(Some(bounds)) => Some(bounds),
        Some(None) => return (416, Vec::new(), None),
    };
    let (from, to) = bounds.unwrap_or((0, None));
    match blocking(async move { relay.read_file(token, from, to).await }).await {
        Ok(Some((bytes, size))) => match bounds {
            None => (200, bytes, None),
            Some(_) if from >= size => (416, Vec::new(), Some(format!("bytes */{size}"))),
            Some(_) => {
                let last = from + bytes.len() as u64 - 1;
                (206, bytes, Some(format!("bytes {from}-{last}/{size}")))
            }
        },
        Ok(None) => (404, Vec::new(), None),
        Err(_) => (503, Vec::new(), None),
    }
}

/// The first and, if given, the last byte of `bytes=<first>-[<last>]`;
/// none for any other form, a suffix range or several ranges included.
fn parse_range(range: &str) -> Option<(u64, Option<u64>)> {
    let (first, last) = range.trim().strip_prefix("bytes=")?.split_once('-')?;
    let first = first.trim().parse().ok()?;
    let last = match last.trim() {
        "" => None,
        last => Some(last.parse::<u64>().ok().filter(|last| *last >= first)?),
    };
    Some((first, last))
}

/// The rest of a body of `length` bytes, after the `body` read with the
/// head; none when the peer sends more or stops.
async fn read_body<S>(
    stream: &mut TcpStream,
    shared: &Arc<Shared<S>>,
    length: usize,
    mut body: Vec<u8>,
) -> Option<Vec<u8>> {
    if body.len() > length {
        return None;
    }
    body.reserve_exact(length - body.len());
    // Each read must make progress within the handshake timeout, so a
    // peer that stops sending holds its place only so long.
    let mut chunk = vec![0u8; 64 * 1024];
    while body.len() < length {
        let want = (length - body.len()).min(chunk.len());
        let read = tokio::time::timeout(shared.handshake_timeout, stream.read(&mut chunk[..want]));
        match read.await {
            Ok(Ok(n)) if n > 0 => body.extend_from_slice(&chunk[..n]),
            _ => return None,
        }
    }
    Some(body)
}

/// `GET /frames/<token>`: the entry's frame.
async fn get<S: TokenUrls + 'static>(relay: Arc<Relay<S>>, token: Token) -> (u16, Vec<u8>) {
    match blocking(async move { relay.download(token).await }).await {
        Ok(Some(frame)) => (200, frame),
        Ok(None) => (404, Vec::new()),
        Err(_) => (503, Vec::new()),
    }
}

/// Writes the response, which any origin may read, and closes the
/// connection.
async fn respond<S>(stream: TcpStream, shared: &Arc<Shared<S>>, status: u16, body: Vec<u8>) {
    respond_with(stream, shared, status, body, "").await;
}

/// Writes the response with the `extra` header lines, which any origin may
/// read, `Content-Range` included, and closes the connection.
async fn respond_with<S>(
    stream: TcpStream,
    shared: &Arc<Shared<S>>,
    status: u16,
    body: Vec<u8>,
    extra: &str,
) {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        404 => "Not Found",
        411 => "Length Required",
        413 => "Content Too Large",
        416 => "Range Not Satisfiable",
        _ => "Service Unavailable",
    };
    let content_type = if body.is_empty() {
        ""
    } else {
        "Content-Type: application/octet-stream\r\n"
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\n{content_type}{extra}\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Content-Range\r\nConnection: close\r\n\r\n",
        body.len()
    );
    write_and_close(stream, shared, head.into_bytes(), body).await;
}

/// Writes `head` and `body` and closes the connection. Before it closes,
/// it reads and drops what the peer still sends, for a short while, so a
/// refused body does not reset the connection before the peer reads the
/// response.
async fn write_and_close<S>(
    mut stream: TcpStream,
    shared: &Arc<Shared<S>>,
    head: Vec<u8>,
    body: Vec<u8>,
) {
    let write = async {
        stream.write_all(&head).await?;
        stream.write_all(&body).await?;
        stream.shutdown().await
    };
    if !matches!(
        tokio::time::timeout(shared.write_timeout, write).await,
        Ok(Ok(()))
    ) {
        return;
    }
    let linger = Duration::from_secs(1).min(shared.handshake_timeout);
    let deadline = Instant::now() + linger;
    let mut sink = [0u8; 16 * 1024];
    while let Ok(Ok(n)) = tokio::time::timeout_at(deadline, stream.read(&mut sink)).await {
        if n == 0 {
            break;
        }
    }
}
