//! RFC 0007, "Stored files", over a real socket: a writer asks
//! `file-upload` for part URLs, puts each part to its URL, `PUT
//! /parts/<token>`, which takes exactly the part's size and SHA-256 hash,
//! and commits; a reader asks `file-fetch` for a URL, `GET
//! /files/<token>`, which serves the file whole or by range. Both URLs
//! answer CORS for any origin, as the URLs of large changes do.

mod support;

use ncdb_core::cbor::Value;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::Role;
use ncdb_core::sealed_file::{FileId, IdHasher, PART};
use ncdb_relay::wire::to_text;
use support::http::{self, Response};
use support::space::Space;
use support::*;

/// A sealed file of `size` bytes as the relay sees it: any bytes, its
/// parts' hashes and its id.
struct Sealed {
    bytes: Vec<u8>,
    id: FileId,
    hashes: Vec<[u8; 32]>,
}

fn sealed(size: usize, fill: u8) -> Sealed {
    let bytes: Vec<u8> = (0..size).map(|i| fill ^ (i % 253) as u8).collect();
    let mut hasher = IdHasher::new();
    hasher.update(&bytes);
    let (id, hashes) = hasher.finish();
    Sealed { bytes, id, hashes }
}

fn upload(req: u64, space: SpaceId, file: &Sealed) -> Value {
    let hashes = file
        .hashes
        .iter()
        .map(|hash| Value::Bytes(hash.to_vec()))
        .collect();
    message(
        "file-upload",
        Some(req),
        &[
            (3, Value::Bytes(space.0.to_vec())),
            (4, Value::Bytes(file.id.0.to_vec())),
            (5, Value::Unsigned(file.bytes.len() as u64)),
            (6, Value::Array(hashes)),
        ],
    )
}

fn about(kind: &str, req: u64, space: SpaceId, file: &Sealed) -> Value {
    message(
        kind,
        Some(req),
        &[
            (3, Value::Bytes(space.0.to_vec())),
            (4, Value::Bytes(file.id.0.to_vec())),
        ],
    )
}

/// The parts of a `file-upload` answer: each one's number and URL.
fn parts(answer: &Value) -> Vec<(u64, String)> {
    assert_eq!(kind(answer), "file-upload", "{answer:?}");
    array(field(answer, 3))
        .iter()
        .map(|part| {
            assert_eq!(keys(part), [1, 2]);
            (uint(field(part, 1)), text(field(part, 2)).to_owned())
        })
        .collect()
}

/// `PUT` of a part with its checksum header, as a member sends it to every
/// relay.
async fn put_part(url: &str, bytes: &[u8], hash: &[u8; 32]) -> Response {
    let checksum = to_text(hash);
    let headers = [("x-amz-checksum-sha256", checksum.as_str())];
    http::request_with_headers("PUT", url, &headers, bytes.len(), bytes).await
}

/// A server, a writer (member 1) and a reader (member 2) of a space of 0.
struct Held {
    writer: Client,
    reader: Client,
    space: SpaceId,
    _dir: TempDir,
}

async fn held() -> Held {
    let (addr, dir) = server().await;
    let (mut admin, _) = Client::member(addr, 0).await;
    let mut space = Space::new(0);
    let genesis = space.genesis.clone();
    let writer = space.add(0, 1, Role::Writer, &[&genesis]);
    let reader = space.add(0, 2, Role::Reader, &[&writer]);
    let pushed = admin
        .push(1, space.space, &[&genesis, &writer, &reader])
        .await;
    assert_eq!(pushed, [accepted(1), accepted(2), accepted(3)]);
    Held {
        writer: Client::member(addr, 1).await.0,
        reader: Client::member(addr, 2).await.0,
        space: space.space,
        _dir: dir,
    }
}

impl Held {
    /// Uploads and commits `file` as the writer.
    async fn store(&mut self, file: &Sealed) {
        let granted = self.writer.ask(&upload(10, self.space, file)).await;
        for (n, url) in parts(&granted) {
            let part = file.bytes.chunks(PART).nth(n as usize).unwrap();
            let put = put_part(&url, part, &file.hashes[n as usize]).await;
            assert_eq!(put.status, 200, "{put:?}");
        }
        let committed = self
            .writer
            .ask(&about("file-commit", 11, self.space, file))
            .await;
        assert_eq!(committed, message("file-commit", Some(11), &[]));
    }

    /// The URL and size `file-fetch` answers the reader.
    async fn fetch(&mut self, file: &Sealed) -> (String, u64) {
        let fetched = self
            .reader
            .ask(&about("file-fetch", 20, self.space, file))
            .await;
        assert_eq!(kind(&fetched), "file-fetch", "{fetched:?}");
        assert_eq!(keys(&fetched), [1, 2, 3, 4]);
        (
            text(field(&fetched, 3)).to_owned(),
            uint(field(&fetched, 4)),
        )
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_goes_up_in_parts_and_comes_down_whole_or_by_range() {
    let mut held = held().await;
    let file = sealed(PART + 1000, 1);
    let granted = held.writer.ask(&upload(2, held.space, &file)).await;
    let urls = parts(&granted);
    assert_eq!(urls.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [0, 1]);
    assert!(
        urls.iter().all(|(_, url)| url.contains("/parts/")),
        "{urls:?}"
    );
    held.store(&file).await;

    let (url, size) = held.fetch(&file).await;
    assert!(url.contains("/files/"), "{url}");
    assert_eq!(size, file.bytes.len() as u64);
    let whole = http::get(&url).await;
    assert_eq!(whole.status, 200);
    assert_eq!(whole.body, file.bytes);
    let start = PART - 10;
    let range = format!("bytes={start}-{}", start + 19);
    let headers = [("Range", range.as_str())];
    let part = http::request_with_headers("GET", &url, &headers, 0, &[]).await;
    assert_eq!(part.status, 206, "{part:?}");
    assert_eq!(part.body, &file.bytes[start..start + 20]);
    let content_range = format!("bytes {start}-{}/{size}", start + 19);
    assert_eq!(part.header("content-range"), Some(content_range.as_str()));
    let tail = format!("bytes={start}-");
    let headers = [("Range", tail.as_str())];
    let rest = http::request_with_headers("GET", &url, &headers, 0, &[]).await;
    assert_eq!(rest.status, 206);
    assert_eq!(rest.body, &file.bytes[start..]);
    let past = format!("bytes={size}-");
    let headers = [("Range", past.as_str())];
    let none = http::request_with_headers("GET", &url, &headers, 0, &[]).await;
    assert_eq!(none.status, 416);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_part_url_takes_only_the_parts_size_hash_and_checksum() {
    let mut held = held().await;
    let file = sealed(1000, 2);
    let granted = held.writer.ask(&upload(2, held.space, &file)).await;
    let (_, url) = parts(&granted).remove(0);
    let hash = file.hashes[0];
    let mut changed = file.bytes.clone();
    changed[3] ^= 1;
    assert_eq!(put_part(&url, &changed, &hash).await.status, 400);
    assert_eq!(put_part(&url, &file.bytes[..999], &hash).await.status, 400);
    // Another checksum than the part's, even for the right bytes.
    assert_eq!(put_part(&url, &file.bytes, &[7; 32]).await.status, 400);
    // Without a checksum header the bytes still must hash to the part's.
    assert_eq!(http::put(&url, &file.bytes).await.status, 200);
    let token_free = url.replace("/parts/", "/parts/0");
    assert_eq!(http::put(&token_free, &file.bytes).await.status, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_file_answers_stored_and_errors_carry_their_codes() {
    let mut held = held().await;
    let file = sealed(500, 3);
    let missing = held
        .writer
        .ask(&about("file-commit", 2, held.space, &file))
        .await;
    assert_eq!(code_of(&missing), "file_missing");
    let fetched = held
        .reader
        .ask(&about("file-fetch", 3, held.space, &file))
        .await;
    assert_eq!(code_of(&fetched), "file_missing");
    let refused = held.reader.ask(&upload(4, held.space, &file)).await;
    assert_eq!(code_of(&refused), "not_member");
    held.store(&file).await;
    let again = held.writer.ask(&upload(5, held.space, &file)).await;
    assert_eq!(
        again,
        message("file-upload", Some(5), &[(4, Value::Bool(true))])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_preflights_allow_any_origin_to_put_a_part_and_get_a_range() {
    let (addr, _dir) = server().await;
    let token = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    let preflight = |path: String, method: &'static str, headers: &'static str| async move {
        let asked = [
            ("Origin", "https://app.example"),
            ("Access-Control-Request-Method", method),
            ("Access-Control-Request-Headers", headers),
        ];
        let url = format!("http://{addr}{path}");
        http::request_with_headers("OPTIONS", &url, &asked, 0, &[]).await
    };
    let put = preflight(format!("/parts/{token}"), "PUT", "x-amz-checksum-sha256").await;
    assert_eq!(put.status, 204, "{put:?}");
    assert_eq!(put.header("access-control-allow-origin"), Some("*"));
    assert_eq!(put.header("access-control-allow-methods"), Some("PUT"));
    let allowed = put.header("access-control-allow-headers").unwrap_or("");
    assert!(allowed.contains("x-amz-checksum-sha256"), "{allowed}");
    let get = preflight(format!("/files/{token}"), "GET", "range").await;
    assert_eq!(get.status, 204, "{get:?}");
    assert_eq!(get.header("access-control-allow-methods"), Some("GET"));
    let allowed = get.header("access-control-allow-headers").unwrap_or("");
    assert!(allowed.contains("range"), "{allowed}");
}

/// The code of an `error` message.
fn code_of(answer: &Value) -> &str {
    assert_eq!(kind(answer), "error", "{answer:?}");
    text(field(answer, 3))
}
