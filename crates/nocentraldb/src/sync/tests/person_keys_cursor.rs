//! A `person-keys` answer whose `next` does not move past the cursor
//! (NOC-1025): a relay that names the same `next` again, or one before the
//! records it served, would keep the member asking forever. The SDK ends
//! the session as lost instead, after two requests on each connection,
//! and tries again on a new one. A middleman in front of the relay sets
//! every answer's `next` to the same id.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ncdb_core::cbor::{Key, Value as Cbor};

use super::middleman::{Act, Middleman, is};
use super::support::*;
use crate::Value;

const ME: Who = 1;

#[tokio::test(flavor = "multi_thread")]
async fn a_next_that_does_not_move_past_the_cursor_ends_the_session() {
    let relay = LocalRelay::start().await;
    // The `person-keys` requests of each connection.
    let asked = Arc::new(Mutex::new(BTreeMap::<usize, usize>::new()));
    let counted = asked.clone();
    let stuck = Middleman::start(
        relay.url(),
        Arc::new(move |n, request| {
            if is(request, "person-keys") {
                *counted.lock().unwrap().entry(n).or_default() += 1;
            }
            Act::Forward
        }),
        Arc::new(|_, answer| {
            let Cbor::Map(mut map) = answer else {
                return answer;
            };
            if matches!(map.get(&Key::Unsigned(1)), Some(Cbor::Text(kind)) if kind == "person-keys")
            {
                map.insert(Key::Unsigned(5), Cbor::Bytes(vec![0x11; 16]));
            }
            Cbor::Map(map)
        }),
    )
    .await;
    let lock_json = crate::personal_write_tests::lock();
    let db = open_with(ME, &stuck.url(), &lock_json).await;
    let project = db.spaces().create().await.unwrap();
    project
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap();
    eventually(
        "the member gave up on the connection and opened another",
        || stuck.connections() >= 3,
    )
    .await;
    let asked = asked.lock().unwrap().clone();
    assert!(!asked.is_empty(), "the member asked for the person keys");
    for (connection, requests) in asked {
        assert!(
            requests <= 2,
            "connection {connection} asked {requests} times for one space's person keys"
        );
    }
}
