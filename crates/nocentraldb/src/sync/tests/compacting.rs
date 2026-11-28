//! A relay that compacted one space (RFC 0007, `compacted`): a proxy in
//! front of the local relay server that passes every message on, except
//! a `pull` or `subscribe` of that one space, which it answers itself with
//! the error `compacted`, as a relay answers a cursor before a range it
//! moved into the archive. It counts those requests, so a test can see
//! whether the database asks for the space again.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use ncdb_core::cbor::{self, Value};
use ncdb_core::ids::SpaceId;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use super::relay_support::{bytes, get, kind, message, uint};

/// The proxy, on a free local port.
pub struct CompactingRelay {
    addr: SocketAddr,
    connections: Arc<AtomicUsize>,
    asked: Arc<AtomicUsize>,
}

impl CompactingRelay {
    /// A proxy to the relay at `relay` that answers `compacted` to every
    /// `pull` and `subscribe` of `space`.
    pub async fn start(relay: String, space: SpaceId) -> CompactingRelay {
        CompactingRelay::answering(relay, space, &["pull", "subscribe"]).await
    }

    /// A proxy to the relay at `relay` that answers `compacted` to the
    /// requests of `space` whose type is one of `kinds`, and passes the
    /// others on.
    pub async fn answering(
        relay: String,
        space: SpaceId,
        kinds: &'static [&'static str],
    ) -> CompactingRelay {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let addr = listener.local_addr().expect("an address");
        let connections = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(AtomicUsize::new(0));
        let (counted, counted_asks) = (connections.clone(), asked.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                let (relay, asked) = (relay.clone(), counted_asks.clone());
                tokio::spawn(async move {
                    let Ok(member) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    let Ok((upstream, _)) = tokio_tungstenite::connect_async(relay).await else {
                        return;
                    };
                    link(member, upstream, space, kinds, asked).await;
                });
            }
        });
        CompactingRelay {
            addr,
            connections,
            asked,
        }
    }

    pub fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }

    /// How many connections the database opened.
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// How many times the database pulled or subscribed to the compacted
    /// space, over every connection.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

/// A request of the member that the proxy answers itself: one of `space`
/// whose type is one of `kinds`, with its request id.
fn compacted(text: &str, space: SpaceId, kinds: &[&str]) -> Option<Option<u64>> {
    let value = cbor::decode(&ncdb_relay::wire::from_text(text)?).ok()?;
    if !matches!(value, Value::Map(_)) || !kinds.contains(&kind(&value)) {
        return None;
    }
    let asked = get(&value, 3).map(bytes)?;
    (asked == space.0).then(|| get(&value, 2).map(uint))
}

/// Passes messages both ways between `member` and `upstream` until either
/// side closes, and answers the requests [`compacted`] picks itself.
async fn link<M, U>(
    member: M,
    upstream: U,
    space: SpaceId,
    kinds: &[&str],
    asked: Arc<AtomicUsize>,
)
where
    M: StreamExt<Item = Result<Message, WsError>> + SinkExt<Message> + Unpin,
    U: StreamExt<Item = Result<Message, WsError>> + SinkExt<Message> + Unpin,
{
    let (mut to_member, mut from_member) = member.split();
    let (mut to_relay, mut from_relay) = upstream.split();
    loop {
        tokio::select! {
            frame = from_member.next() => {
                let Some(Ok(frame)) = frame else { return };
                if let Message::Text(text) = &frame
                    && let Some(req) = compacted(text, space, kinds)
                {
                    asked.fetch_add(1, Ordering::SeqCst);
                    let error = message(
                        "error",
                        req,
                        &[(3, Value::Text("compacted".to_owned()))],
                    );
                    let text = ncdb_relay::wire::to_text(&cbor::encode(&error));
                    if to_member.send(Message::Text(text.into())).await.is_err() {
                        return;
                    }
                    continue;
                }
                if to_relay.send(frame).await.is_err() {
                    return;
                }
            }
            frame = from_relay.next() => {
                let Some(Ok(frame)) = frame else { return };
                if to_member.send(frame).await.is_err() {
                    return;
                }
            }
        }
    }
}
