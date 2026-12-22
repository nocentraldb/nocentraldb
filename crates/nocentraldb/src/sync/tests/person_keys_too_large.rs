//! A relay from before RFC 0007 paged `person-keys` answers a space whose
//! records do not fit into one message with `too_large` (NOC-1025). The
//! SDK names the code in the sync status and goes on: the connection
//! stays, and the database's other writes still reach the relay. A
//! WebSocket middleman in front of the relay answers every `person-keys`
//! so and forwards every other message as it is.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use ncdb_core::cbor::{self, Key, Value as Cbor};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use super::support::*;
use crate::Value;
use crate::sync::Connection;

const ME: Who = 1;

/// The middleman on a free local port, and how many connections and
/// `person-keys` requests reached it.
struct OldRelay {
    addr: std::net::SocketAddr,
    connections: Arc<AtomicUsize>,
    asked: Arc<AtomicUsize>,
}

impl OldRelay {
    async fn start(target: String) -> OldRelay {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let addr = listener.local_addr().expect("an address");
        let connections = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(AtomicUsize::new(0));
        let (counted, asking) = (connections.clone(), asked.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(link(stream, target.clone(), asking.clone()));
            }
        });
        OldRelay {
            addr,
            connections,
            asked,
        }
    }

    fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }
}

fn field(value: &Cbor, k: u64) -> Option<&Cbor> {
    match value {
        Cbor::Map(map) => map.get(&Key::Unsigned(k)),
        _ => None,
    }
}

/// `error {req, too_large}`.
fn too_large(req: Option<Cbor>) -> Message {
    let mut error = BTreeMap::from([(Key::Unsigned(1), Cbor::Text("error".into()))]);
    if let Some(req) = req {
        error.insert(Key::Unsigned(2), req);
    }
    error.insert(Key::Unsigned(3), Cbor::Text("too_large".into()));
    let bytes = cbor::encode(&Cbor::Map(error));
    Message::Text(ncdb_relay::wire::to_text(&bytes).into())
}

/// One member's connection through the middleman.
async fn link(stream: TcpStream, target: String, asked: Arc<AtomicUsize>) {
    let Ok(member) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let Ok((relay, _)) = tokio_tungstenite::connect_async(target.as_str()).await else {
        return;
    };
    let (mut to_member, mut from_member) = member.split();
    let (mut to_relay, mut from_relay) = relay.split();
    loop {
        tokio::select! {
            message = from_member.next() => {
                let Some(Ok(message)) = message else { return };
                if let Message::Text(text) = &message
                    && let Some(request) = ncdb_relay::wire::from_text(text)
                        .and_then(|bytes| cbor::decode(&bytes).ok())
                    && matches!(field(&request, 1), Some(Cbor::Text(kind)) if kind == "person-keys")
                {
                    asked.fetch_add(1, Ordering::SeqCst);
                    if to_member.send(too_large(field(&request, 2).cloned())).await.is_err() {
                        return;
                    }
                    continue;
                }
                if to_relay.send(message).await.is_err() {
                    return;
                }
            }
            message = from_relay.next() => {
                let Some(Ok(message)) = message else { return };
                if to_member.send(message).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_too_large_answer_to_person_keys_is_named_in_the_status_and_the_session_goes_on() {
    let relay = LocalRelay::start().await;
    let old = OldRelay::start(relay.url()).await;
    let lock_json = crate::personal_write_tests::lock();
    let db = open_with(ME, &old.url(), &lock_json).await;
    let project = db.spaces().create().await.unwrap();
    project
        .write(|tx| {
            tx.create("projects", [("name", Value::from("Anna Schmidt"))])?;
            Ok(())
        })
        .await
        .unwrap();
    eventually("the relay was asked for the person keys", || {
        old.asked.load(Ordering::SeqCst) > 0
    })
    .await;
    eventually("the status names too_large", || {
        db.sync().current().error.as_deref() == Some("too_large")
    })
    .await;

    // The session goes on: a later write reaches the relay on the same
    // connection.
    let other = db.spaces().create().await.unwrap();
    other
        .write(|tx| {
            tx.create("tasks", [("title", Value::from("after the refusal"))])?;
            Ok(())
        })
        .await
        .unwrap();
    let status = synced(&db).await;
    assert_eq!(status.connection, Connection::Connected);
    assert_eq!(
        old.connections.load(Ordering::SeqCst),
        1,
        "the refusal did not end the connection"
    );
}
