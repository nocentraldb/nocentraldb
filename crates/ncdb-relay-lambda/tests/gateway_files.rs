//! RFC 0015, "Stored file bytes", behind the local stand-in for API
//! Gateway: the operator's limit, `NCDB_FILE_BYTES`, reaches the relay the
//! function builds from its settings, and a commit above it answers
//! `file_quota`, as on the WebSocket server. The harness serves each part's
//! URL through the relay core's token, as the server does.

#[path = "../../ncdb-relay-server/tests/support/mod.rs"]
mod support;

use std::collections::HashMap;

use ncdb_core::cbor::Value;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::Role;
use ncdb_core::sealed_file::{FileId, IdHasher};
use ncdb_relay::Relay;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::wire::to_text;
use ncdb_relay_lambda::harness::Gateway;
use ncdb_relay_lambda::settings::Settings;
use support::space::{Space, account};
use support::*;

/// The function's settings with `NCDB_FILE_BYTES` set to `limit`, and the
/// account of the test's spaces allowed.
fn settings(limit: &str) -> Settings {
    let allowed = account()
        .verifying_key()
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let vars: HashMap<&str, String> = HashMap::from([
        ("NCDB_RELAY_ID", "5e".repeat(16)),
        ("NCDB_ALLOWED_ACCOUNTS", allowed),
        ("NCDB_TABLE_PREFIX", "ncdb-test-".to_owned()),
        ("NCDB_BUCKET", "ncdb-test-frames".to_owned()),
        (
            "NCDB_CONNECTIONS_URL",
            "https://example.execute-api.eu-central-1.amazonaws.com/test".to_owned(),
        ),
        ("NCDB_FILE_BYTES", limit.to_owned()),
    ]);
    Settings::from_vars(|name| vars.get(name).cloned()).expect("valid settings")
}

/// A sealed file of `size` bytes as the relay sees it.
fn sealed(size: usize) -> (Vec<u8>, FileId, Vec<[u8; 32]>) {
    let bytes: Vec<u8> = (0..size).map(|i| (i % 253) as u8).collect();
    let mut hasher = IdHasher::new();
    hasher.update(&bytes);
    let (id, hashes) = hasher.finish();
    (bytes, id, hashes)
}

fn about(kind: &str, req: u64, space: SpaceId, id: FileId, more: &[(u64, Value)]) -> Value {
    let mut fields = vec![
        (3, Value::Bytes(space.0.to_vec())),
        (4, Value::Bytes(id.0.to_vec())),
    ];
    fields.extend(more.iter().cloned());
    message(kind, Some(req), &fields)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_commit_above_ncdb_file_bytes_answers_file_quota() {
    let dir = TempDir::new();
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let relay = Relay::new(store, settings("100").config());
    let gateway = Gateway::bind("127.0.0.1:0", relay, RELAY_ID)
        .await
        .expect("the gateway binds");
    let addr = gateway.local_addr().expect("an address");
    tokio::spawn(gateway.run());

    let (mut admin, _) = Client::member(addr, 0).await;
    let mut space = Space::new(0);
    let genesis = space.genesis.clone();
    let writer = space.add(0, 1, Role::Writer, &[&genesis]);
    let pushed = admin.push(1, space.space, &[&genesis, &writer]).await;
    assert_eq!(pushed, [accepted(1), accepted(2)]);
    let (mut writer, _) = Client::member(addr, 1).await;

    let (bytes, id, hashes) = sealed(150);
    let checksum = to_text(&hashes[0]);
    let hashes = hashes.iter().map(|h| Value::Bytes(h.to_vec())).collect();
    let size = (5, Value::Unsigned(bytes.len() as u64));
    let granted = writer
        .ask(&about(
            "file-upload",
            2,
            space.space,
            id,
            &[size, (6, Value::Array(hashes))],
        ))
        .await;
    assert_eq!(kind(&granted), "file-upload", "{granted:?}");
    let parts = array(field(&granted, 3));
    assert_eq!(parts.len(), 1);
    let url = text(field(&parts[0], 2)).to_owned();
    let headers = [("x-amz-checksum-sha256", checksum.as_str())];
    let put = http::request_with_headers("PUT", &url, &headers, bytes.len(), &bytes).await;
    assert_eq!(put.status, 200, "{put:?}");

    let committed = writer
        .ask(&about("file-commit", 3, space.space, id, &[]))
        .await;
    assert_eq!(committed, error(Some(3), "file_quota"));
}
