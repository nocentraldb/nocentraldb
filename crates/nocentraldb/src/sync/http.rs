//! A small, strict HTTP/1.1 client for the upload and download URLs of
//! large changes (RFC 0007, "Large changes"): one request per connection,
//! `Connection: close`, over TLS for `https://` (`super::tls`) or plain
//! for `http://`. It refuses what it does not need: a response head
//! longer than [`MAX_HEAD`], a response without `Content-Length` or with
//! `Transfer-Encoding`, a redirect or any other status than success, and a
//! body other than the declared size. A download reads exactly the size the
//! relay announced and nothing after it.

use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::session::files::part_time::PART_IDLE;

/// The largest frame the relay accepts: 16 MiB (RFC 0007, "Large
/// changes").
pub(crate) const MAX_FRAME: u64 = 16 * 1024 * 1024;

/// The longest response head the client reads.
const MAX_HEAD: usize = 8 * 1024;

/// The longest one request may take, a 16 MiB body included. The tests
/// shorten it.
const TRANSFER: Duration = if cfg!(test) {
    Duration::from_secs(10)
} else {
    Duration::from_secs(5 * 60)
};

/// The longest a step of a stored file's download, and the connecting of
/// a part's put, may go without progress: a slow line keeps going as long
/// as bytes move, however long the whole transfer takes (pm, 2026-12-21,
/// NOC-853). A part's own steps get [`PART_IDLE`]. The tests shorten it.
const IDLE: Duration = if cfg!(test) {
    Duration::from_secs(5)
} else {
    Duration::from_secs(30)
};

/// How many bytes of a part go out between two checks of [`PART_IDLE`].
const STEP: usize = 64 * 1024;

/// Why a request failed. A failure never carries the URL, which holds a
/// token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// Not an `http://` or `https://` URL.
    Unsupported,
    /// The connection failed, or the request took longer than [`TRANSFER`].
    Network,
    /// The server answered with this status, not success.
    Status(u16),
    /// The response is not one this client reads.
    Malformed,
    /// The body is not of the size it must be, or larger than 16 MiB.
    Size,
}

/// `GET url`: a body of exactly `size` bytes.
pub(crate) async fn get(url: &str, size: u64) -> Result<Vec<u8>, Failed> {
    if size > MAX_FRAME {
        return Err(Failed::Size);
    }
    timed(async {
        let (status, length, mut stream, mut body) = exchange("GET", url, &[], "", None).await?;
        if status != 200 {
            return Err(Failed::Status(status));
        }
        if length != Some(size) || body.len() as u64 > size {
            return Err(Failed::Size);
        }
        let rest = (size - body.len() as u64) as usize;
        let start = body.len();
        body.resize(start + rest, 0);
        stream
            .read_exact(&mut body[start..])
            .await
            .map_err(|_| Failed::Network)?;
        Ok(body)
    })
    .await
}

/// `PUT url` with `body`.
pub(crate) async fn put(url: &str, body: &[u8]) -> Result<(), Failed> {
    timed(async {
        let (status, ..) = exchange("PUT", url, body, "", None).await?;
        match status {
            200..=299 => Ok(()),
            status => Err(Failed::Status(status)),
        }
    })
    .await
}

/// `PUT url` with a part of a stored file and its SHA-256 in base64 as
/// `x-amz-checksum-sha256`, which the part's presigned URL signs (RFC
/// 0007, "How stored files go to S3").
/// `time` is for a client that sees no upload progress, as a browser; here
/// each step of the put has its own idle timeout, and it is not read:
/// [`IDLE`] to connect, [`PART_IDLE`] for each write, the flush and the
/// answer (NOC-1106).
pub(crate) async fn put_part(
    url: &str,
    part: &[u8],
    checksum: &str,
    time: std::time::Duration,
) -> Result<(), Failed> {
    let _ = time;
    #[cfg(test)]
    if let Some(failed) = super::http_faults::before(url).await {
        return failed;
    }
    #[cfg(test)]
    let checksum = match super::http_faults::bad_checksum(url) {
        // The SHA-256 of no bytes, which no part has.
        true => "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
        false => checksum,
    };
    let went = async {
        // A checksum is base64, which holds no line break.
        let header = format!("x-amz-checksum-sha256: {checksum}\r\n");
        let idle = Idle {
            connect: IDLE,
            then: PART_IDLE,
        };
        let (status, ..) = exchange("PUT", url, part, &header, Some(idle)).await?;
        match status {
            200..=299 => Ok(()),
            status => Err(Failed::Status(status)),
        }
    }
    .await;
    #[cfg(test)]
    {
        if let Err(Failed::Status(status)) = went {
            super::http_faults::record_refused(url, status);
        }
        super::http_faults::record(url, went.is_ok());
    }
    went
}

/// The CORS preflight a page on `origin` sends before a `method` request
/// with the headers `headers` to `url`: the status and the response head,
/// for the smoke test of a deployed relay's storage (NOC-1011).
#[cfg(test)]
pub(crate) async fn preflight(
    url: &str,
    origin: &str,
    method: &str,
    headers: &str,
) -> Result<(u16, String), Failed> {
    timed(async {
        let target = split(url)?;
        let mut stream = connect(&target).await?;
        let extra = format!(
            "Origin: {origin}\r\nAccess-Control-Request-Method: {method}\r\n\
             Access-Control-Request-Headers: {headers}\r\n"
        );
        let head = head("OPTIONS", &target, 0, &extra);
        stream
            .write_all(head.as_bytes())
            .await
            .map_err(|_| Failed::Network)?;
        stream.flush().await.map_err(|_| Failed::Network)?;
        let mut answer = Vec::new();
        let mut chunk = [0u8; 1024];
        while !answer.windows(4).any(|w| w == b"\r\n\r\n") && answer.len() < MAX_HEAD {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => answer.extend_from_slice(&chunk[..n]),
            }
        }
        let head = String::from_utf8_lossy(&answer).into_owned();
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|status| status.parse().ok())
            .ok_or(Failed::Malformed)?;
        Ok((status, head))
    })
    .await
}

/// `GET url` of a stored file of `total` sealed bytes, from byte `from` on,
/// with a `Range` header when `from` is not 0: `sink` takes the body piece
/// by piece, and stops the download when it answers `false`. The body must
/// be the `total - from` bytes the range names (RFC 0022, "At the relay").
/// As a part's upload, it may take as long as bytes move.
pub(crate) async fn get_from(
    url: &str,
    from: u64,
    total: u64,
    sink: &mut impl FnMut(&[u8]) -> bool,
) -> Result<(), Failed> {
    let want = total.checked_sub(from).ok_or(Failed::Size)?;
    #[cfg(test)]
    super::http_faults::hold_get(url).await;
    #[cfg(test)]
    let budget = super::http_faults::before_get(url, from)?;
    let range = match from {
        0 => String::new(),
        from => format!("Range: bytes={from}-\r\n"),
    };
    let (status, length, mut stream, body) =
        exchange("GET", url, &[], &range, Some(Idle::all(IDLE))).await?;
    match (status, from) {
        (200, 0) | (206, _) => {}
        (status, _) => return Err(Failed::Status(status)),
    }
    if length != Some(want) || body.len() as u64 > want {
        return Err(Failed::Size);
    }
    let mut got = body.len() as u64;
    if !body.is_empty() && !sink(&body) {
        return Err(Failed::Malformed);
    }
    let mut buf = vec![0; STEP];
    while got < want {
        #[cfg(test)]
        if budget.is_some_and(|budget| got >= budget as u64) {
            return Err(Failed::Network);
        }
        let room = usize::try_from(want - got)
            .unwrap_or(usize::MAX)
            .min(buf.len());
        let read = step(Some(IDLE), async {
            stream
                .read(&mut buf[..room])
                .await
                .map_err(|_| Failed::Network)
        })
        .await?;
        if read == 0 {
            return Err(Failed::Network);
        }
        got += read as u64;
        if !sink(&buf[..read]) {
            return Err(Failed::Malformed);
        }
    }
    Ok(())
}

async fn timed<T>(
    request: impl std::future::Future<Output = Result<T, Failed>>,
) -> Result<T, Failed> {
    tokio::time::timeout(TRANSFER, request)
        .await
        .unwrap_or(Err(Failed::Network))
}

/// Where a URL leads: over TLS or not, the host as TLS names it, the
/// authority to connect to (`host:port`), the authority as the URL names
/// it, which the `Host` header carries, and the path.
#[derive(Debug, PartialEq, Eq)]
struct Target<'a> {
    tls: bool,
    host: String,
    authority: String,
    named: &'a str,
    path: &'a str,
}

/// The target of an `http://` or `https://` URL with a path.
fn split(url: &str) -> Result<Target<'_>, Failed> {
    let (tls, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (None, Some(rest)) => (false, rest),
        (None, None) => return Err(Failed::Unsupported),
    };
    if rest.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return Err(Failed::Unsupported);
    }
    let slash = rest.find('/').ok_or(Failed::Unsupported)?;
    let (authority, path) = rest.split_at(slash);
    if authority.is_empty() || authority.contains('@') {
        return Err(Failed::Unsupported);
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port))
            if !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && (!host.starts_with('[') || host.ends_with(']')) =>
        {
            (host, port.parse::<u16>().map_err(|_| Failed::Unsupported)?)
        }
        _ if authority.starts_with('[') && !authority.ends_with(']') => {
            return Err(Failed::Unsupported);
        }
        _ => (authority, if tls { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(Failed::Unsupported);
    }
    Ok(Target {
        tls,
        host: host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned(),
        authority: format!("{host}:{port}"),
        named: authority,
        path,
    })
}

/// A connection to a URL's server, over TLS or not.
trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// Connects to `target`, over TLS when it asks for it, verifying the
/// server against the platform's trust store.
async fn connect(target: &Target<'_>) -> Result<Box<dyn Stream>, Failed> {
    let stream = TcpStream::connect(&target.authority)
        .await
        .map_err(|_| Failed::Network)?;
    if !target.tls {
        return Ok(Box::new(stream));
    }
    let config = super::tls::config().ok_or(Failed::Network)?;
    let name = ServerName::try_from(target.host.clone()).map_err(|_| Failed::Unsupported)?;
    let tls = TlsConnector::from(config)
        .connect(name, stream)
        .await
        .map_err(|_| Failed::Network)?;
    Ok(Box::new(tls))
}

/// How long each step of a request may go without moving a byte: the
/// connecting, with TLS, and every step after it.
#[derive(Clone, Copy)]
struct Idle {
    connect: Duration,
    then: Duration,
}

impl Idle {
    /// `idle` for every step.
    fn all(idle: Duration) -> Idle {
        Idle {
            connect: idle,
            then: idle,
        }
    }
}

/// Sends one request and reads its response head: the status, the
/// `Content-Length`, the stream, and the bytes of the body already read.
/// With `idle`, each step that moves no byte for its time fails the
/// request.
async fn exchange(
    method: &str,
    url: &str,
    body: &[u8],
    extra: &str,
    idle: Option<Idle>,
) -> Result<(u16, Option<u64>, Box<dyn Stream>, Vec<u8>), Failed> {
    let target = split(url)?;
    let mut stream = step(idle.map(|idle| idle.connect), connect(&target)).await?;
    let idle = idle.map(|idle| idle.then);
    let head = head(method, &target, body.len(), extra);
    step(idle, async {
        stream
            .write_all(head.as_bytes())
            .await
            .map_err(|_| Failed::Network)
    })
    .await?;
    for piece in body.chunks(STEP) {
        step(idle, async {
            stream.write_all(piece).await.map_err(|_| Failed::Network)
        })
        .await?;
    }
    step(idle, async {
        stream.flush().await.map_err(|_| Failed::Network)
    })
    .await?;
    let mut buf = Vec::with_capacity(1024);
    let end = loop {
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        if buf.len() >= MAX_HEAD {
            return Err(Failed::Malformed);
        }
        let mut chunk = [0u8; 1024];
        let want = chunk.len().min(MAX_HEAD + 4 - buf.len());
        match step(idle, async { Ok(stream.read(&mut chunk[..want]).await) }).await? {
            Ok(0) | Err(_) => return Err(Failed::Network),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let rest = buf.split_off(end + 4);
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| Failed::Malformed)?;
    let (status, length) = parse(head)?;
    Ok((status, length, stream, rest))
}

/// `request`, failed as [`Failed::Network`] when `idle` passes first.
async fn step<T>(
    idle: Option<Duration>,
    request: impl std::future::Future<Output = Result<T, Failed>>,
) -> Result<T, Failed> {
    match idle {
        Some(idle) => tokio::time::timeout(idle, request)
            .await
            .unwrap_or(Err(Failed::Network)),
        None => request.await,
    }
}

/// The head of a request for `target` with a body of `length` bytes. Its
/// `Host` is the authority as the URL names it, without a default port the
/// URL leaves out: a presigned S3 URL signs it that way (NOC-348).
fn head(method: &str, target: &Target<'_>, length: usize, extra: &str) -> String {
    format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nContent-Length: {length}\r\n{extra}Connection: close\r\n\r\n",
        target.path, target.named,
    )
}

/// The status and the `Content-Length` of a response head.
fn parse(head: &str) -> Result<(u16, Option<u64>), Failed> {
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or(Failed::Malformed)?;
    let code = status_line
        .strip_prefix("HTTP/1.1 ")
        .or_else(|| status_line.strip_prefix("HTTP/1.0 "))
        .ok_or(Failed::Malformed)?;
    let code = code.get(..3).ok_or(Failed::Malformed)?;
    if !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Failed::Malformed);
    }
    let status = code.parse().map_err(|_| Failed::Malformed)?;
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(Failed::Malformed)?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(Failed::Malformed);
        }
        if name.eq_ignore_ascii_case("content-length") {
            let parsed: u64 = value.parse().map_err(|_| Failed::Malformed)?;
            if length.is_some_and(|known| known != parsed) {
                return Err(Failed::Malformed);
            }
            length = Some(parsed);
        }
    }
    Ok((status, length))
}

#[cfg(test)]
#[path = "http_part_tests.rs"]
mod part_tests;

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    /// A server that answers one request with `response`, and the URL of
    /// its path `/x`.
    async fn serving(response: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await;
            let _ = stream.write_all(&response).await;
            let _ = stream.shutdown().await;
        });
        format!("http://{addr}/x")
    }

    fn response(head: &str, body: &[u8]) -> Vec<u8> {
        let mut bytes = head.as_bytes().to_vec();
        bytes.extend_from_slice(body);
        bytes
    }

    #[tokio::test]
    async fn a_download_reads_exactly_its_declared_size() {
        let url = serving(response(
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n",
            b"abc",
        ))
        .await;
        assert_eq!(get(&url, 3).await, Ok(b"abc".to_vec()));
    }

    #[tokio::test]
    async fn a_download_of_another_size_fails() {
        let url = serving(response(
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n",
            b"abcd",
        ))
        .await;
        assert_eq!(get(&url, 3).await, Err(Failed::Size));
        let url = serving(response(
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n",
            b"abcdef",
        ))
        .await;
        assert_eq!(get(&url, 3).await, Err(Failed::Size));
    }

    #[tokio::test]
    async fn a_response_without_content_length_or_chunked_fails() {
        let url = serving(response("HTTP/1.1 200 OK\r\n\r\n", b"abc")).await;
        assert_eq!(get(&url, 3).await, Err(Failed::Size));
        let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 3\r\n\r\n";
        let url = serving(response(chunked, b"abc")).await;
        assert_eq!(get(&url, 3).await, Err(Failed::Malformed));
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        let head =
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/y\r\nContent-Length: 0\r\n\r\n";
        let url = serving(response(head, b"")).await;
        assert_eq!(get(&url, 3).await, Err(Failed::Status(302)));
    }

    #[tokio::test]
    async fn a_head_too_long_fails() {
        let head = format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n", "a".repeat(MAX_HEAD));
        let url = serving(response(&head, b"")).await;
        assert_eq!(get(&url, 0).await, Err(Failed::Malformed));
    }

    #[tokio::test]
    async fn a_download_above_the_largest_frame_is_not_asked_for() {
        assert_eq!(
            get("http://127.0.0.1:1/x", MAX_FRAME + 1).await,
            Err(Failed::Size)
        );
    }

    #[tokio::test]
    async fn an_upload_succeeds_on_success_only() {
        let url = serving(response(
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
            b"",
        ))
        .await;
        assert_eq!(put(&url, b"abc").await, Ok(()));
        let url = serving(response(
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
            b"",
        ))
        .await;
        assert_eq!(put(&url, b"abc").await, Err(Failed::Status(404)));
    }

    /// The `Host` header of a request for `url`.
    fn host(url: &str) -> String {
        let head = head("PUT", &split(url).unwrap(), 3, "");
        let line = head
            .split("\r\n")
            .find(|l| l.starts_with("Host: "))
            .unwrap();
        line["Host: ".len()..].to_owned()
    }

    /// A presigned S3 URL signs the `host` header as the URL names it,
    /// without a port (NOC-348): a `Host` with the scheme's default port
    /// added fails S3's signature check.
    #[test]
    fn the_host_header_names_a_port_only_when_the_url_does() {
        let s3 = "bucket.s3.eu-central-1.amazonaws.com";
        assert_eq!(
            host(&format!("https://{s3}/uploads/ab?X-Amz-Expires=900")),
            s3
        );
        assert_eq!(host("http://relay.example/x"), "relay.example");
        assert_eq!(host("http://127.0.0.1:7700/x"), "127.0.0.1:7700");
        assert_eq!(host("https://relay.example:8443/x"), "relay.example:8443");
        assert_eq!(host("https://[::1]/x"), "[::1]");
        assert_eq!(host("https://[::1]:8443/x"), "[::1]:8443");
    }

    #[test]
    fn only_http_and_https_urls_with_a_path_are_read() {
        assert_eq!(split("ftp://relay.example/x"), Err(Failed::Unsupported));
        assert_eq!(split("http://relay.example"), Err(Failed::Unsupported));
        assert_eq!(
            split("http://user@relay.example/x"),
            Err(Failed::Unsupported)
        );
        assert_eq!(split("http://relay.example/x y"), Err(Failed::Unsupported));
        let target = |tls, host: &str, authority: &str, named, path| Target {
            tls,
            host: host.to_owned(),
            authority: authority.to_owned(),
            named,
            path,
        };
        assert_eq!(
            split("http://relay.example/frames/ab"),
            Ok(target(
                false,
                "relay.example",
                "relay.example:80",
                "relay.example",
                "/frames/ab"
            ))
        );
        assert_eq!(
            split("https://relay.example/frames/ab"),
            Ok(target(
                true,
                "relay.example",
                "relay.example:443",
                "relay.example",
                "/frames/ab"
            ))
        );
        assert_eq!(
            split("http://127.0.0.1:7700/x"),
            Ok(target(
                false,
                "127.0.0.1",
                "127.0.0.1:7700",
                "127.0.0.1:7700",
                "/x"
            ))
        );
        assert_eq!(
            split("https://[::1]:8443/x"),
            Ok(target(true, "::1", "[::1]:8443", "[::1]:8443", "/x"))
        );
    }
}
