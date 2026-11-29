//! RFC 0007, "Keys and the person-key store", behind the local stand-in for
//! API Gateway: the Lambda handler answers `keys {req, space, epoch, after}`
//! as the WebSocket server does, with the genesis and the membership
//! entries at key 6, in pages that each fit one message (NOC-658).

#[path = "../../ncdb-relay-server/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;

use ncdb_core::cbor::Value;
use ncdb_core::change::Change;
use ncdb_core::ids::SpaceId;
use ncdb_core::membership::Role;
use ncdb_relay::sqlite::SqliteStore;
use ncdb_relay::{Config, Relay};
use ncdb_relay_lambda::harness::Gateway;
use support::space::{Space, account};
use support::*;

fn keys(req: u64, space: SpaceId, epoch: &[u8], after: u64) -> Value {
    message(
        "keys",
        Some(req),
        &[
            (3, Value::Bytes(space.0.to_vec())),
            (4, Value::Bytes(epoch.to_vec())),
            (5, Value::Unsigned(after)),
        ],
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handler_answers_keys_in_pages_with_the_membership_entries() {
    let dir = TempDir::new();
    let store = SqliteStore::open(&dir.database()).expect("the database opens");
    let config = Config::new(BTreeSet::from([account().verifying_key().to_bytes()]));
    let gateway = Gateway::bind("127.0.0.1:0", Relay::new(store, config), RELAY_ID)
        .await
        .expect("the gateway binds");
    let addr = gateway.local_addr().expect("an address");
    tokio::spawn(gateway.run());
    let (mut creator, welcome) = Client::member(addr, 0).await;
    let mut space = Space::new(0);
    let mut log = vec![space.genesis.clone()];
    for member in 10..=120u8 {
        let previous = log.last().expect("a change").clone();
        log.push(space.add(0, member, Role::Reader, &[&previous]));
    }
    for (n, chunk) in log.chunks(20).enumerate() {
        let chunk: Vec<&Change> = chunk.iter().collect();
        creator.push(n as u64 + 1, space.space, &chunk).await;
    }

    let (mut reader, _) = Client::member(addr, 10).await;
    let (mut after, mut positions, mut pages) = (0, Vec::new(), 0u64);
    loop {
        let answer = reader
            .ask(&keys(100 + pages, space.space, &welcome.epoch, after))
            .await;
        assert_eq!(kind(&answer), "keys", "{answer:?}");
        pages += 1;
        positions.extend(array(field(&answer, 6)).iter().map(|e| uint(field(e, 1))));
        match get(&answer, 7) {
            Some(next) => after = uint(next),
            None => break,
        }
    }
    assert!(pages > 1, "{pages} pages");
    assert_eq!(positions, (1..=log.len() as u64).collect::<Vec<_>>());
    let stale = reader.ask(&keys(1, space.space, &[0xee; 16], 0)).await;
    assert_eq!(stale, error(Some(1), "epoch_changed"));
}
