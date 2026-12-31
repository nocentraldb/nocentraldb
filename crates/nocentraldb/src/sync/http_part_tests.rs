//! The idle timeout of a part of a stored file, natively (NOC-1106): the
//! system takes the first megabytes of a part into the socket's buffer at
//! once and wakes the writer only once about a third of it drained, and
//! the answer comes only after the rest drained, so on a slow line a step
//! of a part waits far longer than any other request while its bytes
//! still move. A part's writes, its flush and the wait for its answer get
//! the long idle; connecting and downloads keep the short one.

use std::time::Instant;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;

/// A server that reads one request of `length` body bytes whole, waits
/// `after`, then answers `200`; the URL of its path `/x`.
async fn answering_after(length: usize, after: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut read = Vec::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = stream.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                return;
            }
            read.extend_from_slice(&buf[..n]);
            let end = read.windows(4).position(|w| w == b"\r\n\r\n");
            if end.is_some_and(|end| read.len() >= end + 4 + length) {
                break;
            }
        }
        tokio::time::sleep(after).await;
        let _ = stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .await;
        let _ = stream.shutdown().await;
    });
    format!("http://{addr}/x")
}

/// A server that takes connections and never answers; the URL of its path
/// `/x`.
async fn silent() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            held.push(stream);
        }
    });
    format!("http://{addr}/x")
}

/// The checksum the native put sends along; the test servers do not read
/// it.
const CHECKSUM: &str = "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";

#[tokio::test]
async fn a_part_whose_answer_comes_later_than_the_short_idle_goes_up() {
    let part = vec![7u8; 3 * STEP + 5];
    let url = answering_after(part.len(), IDLE + Duration::from_secs(2)).await;
    assert_eq!(
        put_part(&url, &part, CHECKSUM, Duration::ZERO).await,
        Ok(()),
        "the answer of a part may come after the short idle"
    );
}

#[tokio::test]
async fn a_stored_file_download_without_an_answer_fails_after_the_short_idle() {
    let url = silent().await;
    let started = Instant::now();
    assert_eq!(
        get_from(&url, 0, 3, &mut |_| true).await,
        Err(Failed::Network)
    );
    let took = started.elapsed();
    assert!(
        took >= IDLE && took < IDLE + Duration::from_secs(3),
        "a download keeps the short idle: {took:?}"
    );
}

#[tokio::test]
async fn a_part_without_an_answer_fails_after_the_long_idle() {
    let url = silent().await;
    let started = Instant::now();
    assert_eq!(
        put_part(&url, &[7u8; 3], CHECKSUM, Duration::ZERO).await,
        Err(Failed::Network)
    );
    let took = started.elapsed();
    assert!(
        took >= PART_IDLE && took < PART_IDLE + Duration::from_secs(3),
        "a part waits the long idle for its answer, and no longer: {took:?}"
    );
}
