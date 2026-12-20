//! The presigned URLs of stored files against the AWS Emulator (RFC 0007,
//! "How stored files go to S3"; NOC-852): a part's URL puts exactly its
//! bytes into the upload's multipart upload, under the checksum the member
//! announced, and nothing else; a committed file's URL serves it, by range
//! too. Ignored unless an emulator runs on this machine
//! (docs/aws-emulator.md); the CI job `aws-emulator` runs them, and they
//! refuse to run against anything but an emulator on this machine.

use std::collections::BTreeSet;

use aws_config::BehaviorVersion;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ncdb_core::ids::{MemberId, SpaceId};
use ncdb_relay::store::file::{Charge, FileStore, FileUpload, StoredFile};
use ncdb_relay::store::{FileId, Token};
use ncdb_relay::{Config, GrantedPart, Relay};
use ncdb_relay_aws::{AwsStore, Names, schema};
use ncdb_relay_lambda::FileUrls;
use ncdb_relay_lambda::s3::S3Urls;
use sha2::{Digest, Sha256};

const SPACE: SpaceId = SpaceId([0x5c; 16]);
const FILE: FileId = FileId([0x6d; 32]);

/// Refuses real credentials and any endpoint but a loopback address.
fn emulator_only() {
    for name in [
        "AWS_ACCESS_KEY_ID",
        "AWS_SECRET_ACCESS_KEY",
        "AWS_SESSION_TOKEN",
        "AWS_PROFILE",
    ] {
        assert!(
            std::env::var_os(name).is_none(),
            "{name} is set: unset real credentials"
        );
    }
    let url = std::env::var("AWS_ENDPOINT_URL").expect("AWS_ENDPOINT_URL names the emulator");
    let host = url
        .trim_start_matches("https://")
        .split([':', '/'])
        .next()
        .unwrap_or_default();
    assert!(
        matches!(host, "127.0.0.1" | "localhost"),
        "not a loopback address: {url}"
    );
}

/// An HTTPS client that trusts the emulator's certificate.
fn https() -> reqwest::Client {
    let path = std::env::var("SSL_CERT_FILE").expect("SSL_CERT_FILE names the emulator's ca.pem");
    let ca = reqwest::Certificate::from_pem(&std::fs::read(path).unwrap()).unwrap();
    reqwest::Client::builder()
        .add_root_certificate(ca)
        .build()
        .unwrap()
}

/// A relay on fresh tables and a bucket of the emulator, the URLs it
/// presigns, and what removes the tables and the bucket.
struct Deployment {
    runtime: tokio::runtime::Runtime,
    relay: Relay<AwsStore>,
    urls: S3Urls,
    db: aws_sdk_dynamodb::Client,
    s3: aws_sdk_s3::Client,
    names: Names,
}

impl Drop for Deployment {
    fn drop(&mut self) {
        let _ = self
            .runtime
            .block_on(schema::delete(&self.db, &self.s3, &self.names));
    }
}

fn deployment() -> Deployment {
    emulator_only();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let config = runtime.block_on(aws_config::defaults(BehaviorVersion::latest()).load());
    let db = aws_sdk_dynamodb::Client::new(&config);
    let s3 = aws_sdk_s3::Client::from_conf(
        aws_sdk_s3::config::Builder::from(&config)
            .force_path_style(true)
            .build(),
    );
    let mut prefix = [0u8; 6];
    getrandom::fill(&mut prefix).unwrap();
    let prefix: String = prefix.iter().map(|b| format!("{b:02x}")).collect();
    let names = Names::with_prefix(&format!("ncdb-{prefix}-"));
    runtime.block_on(schema::create(&db, &s3, &names)).unwrap();
    let store = AwsStore::new(
        db.clone(),
        s3.clone(),
        names.clone(),
        runtime.handle().clone(),
    );
    let relay = Relay::new(store, Config::new(BTreeSet::new()));
    let urls = S3Urls::new(s3.clone(), names.bucket.clone());
    Deployment {
        runtime,
        relay,
        urls,
        db,
        s3,
        names,
    }
}

/// Begins the upload of one part of `bytes` and returns that part's URL.
fn part_url(d: &Deployment, bytes: &[u8]) -> (String, GrantedPart) {
    let hash: [u8; 32] = Sha256::digest(bytes).into();
    let upload = FileUpload {
        member: MemberId([1; 32]),
        size: bytes.len() as u64,
        hashes: vec![hash],
        began_at: 10,
    };
    d.runtime
        .block_on(d.relay.store().begin_file_upload(SPACE, FILE, upload, 0))
        .unwrap();
    let part = GrantedPart {
        n: 0,
        size: bytes.len() as u64,
        hash,
        token: Token([2; 32]),
    };
    let url = d
        .runtime
        .block_on(d.urls.parts(&d.relay, SPACE, FILE, &[part]))
        .unwrap()
        .remove(0);
    (url, part)
}

/// Puts `body` through `url`, with the checksum header when given.
fn put(
    d: &Deployment,
    url: &str,
    body: Vec<u8>,
    checksum: Option<[u8; 32]>,
) -> reqwest::StatusCode {
    let mut request = https().put(url).body(body);
    if let Some(hash) = checksum {
        request = request.header("x-amz-checksum-sha256", STANDARD.encode(hash));
    }
    d.runtime.block_on(request.send()).unwrap().status()
}

#[test]
#[ignore = "needs the AWS Emulator (docs/aws-emulator.md)"]
fn a_part_url_takes_only_its_part_and_a_file_url_serves_it_by_range() {
    let d = deployment();
    let bytes: Vec<u8> = (0..=255).cycle().take(1000).collect();
    let (url, part) = part_url(&d, &bytes);

    let mut other = bytes.clone();
    other[0] ^= 1;
    assert_eq!(
        put(&d, &url, other, Some(part.hash)).as_u16(),
        400,
        "other bytes: BadDigest"
    );
    assert_eq!(
        put(&d, &url, bytes.clone(), None).as_u16(),
        403,
        "no checksum header"
    );
    let other_hash: [u8; 32] = Sha256::digest(b"other bytes").into();
    let checksum = put(&d, &url, bytes.clone(), Some(other_hash));
    assert_eq!(
        checksum.as_u16(),
        403,
        "another checksum than the URL signs"
    );
    let longer = [bytes.as_slice(), &[0]].concat();
    assert_eq!(
        put(&d, &url, longer, Some(part.hash)).as_u16(),
        403,
        "another length"
    );
    let none = d
        .runtime
        .block_on(d.relay.store().held_parts(SPACE, FILE))
        .unwrap();
    assert!(none.is_empty());

    assert!(put(&d, &url, bytes.clone(), Some(part.hash)).is_success());
    let held = d
        .runtime
        .block_on(d.relay.store().held_parts(SPACE, FILE))
        .unwrap();
    assert_eq!(
        held.get(&0).map(|p| (p.hash, p.size)),
        Some((part.hash, 1000))
    );

    let file = StoredFile {
        size: 1000,
        uploader: MemberId([1; 32]),
        committed_at: 20,
    };
    let charge = Charge {
        identity: [3; 32],
        limit: None,
    };
    d.runtime
        .block_on(d.relay.store().commit_file(SPACE, FILE, file, charge))
        .unwrap();
    let url = d
        .runtime
        .block_on(d.urls.file(&d.relay, SPACE, FILE, Token([4; 32])))
        .unwrap();
    let got = d
        .runtime
        .block_on(https().get(&url).header("range", "bytes=100-199").send())
        .unwrap();
    assert_eq!(got.status().as_u16(), 206);
    assert_eq!(
        d.runtime.block_on(got.bytes()).unwrap().to_vec(),
        bytes[100..200].to_vec()
    );
}
