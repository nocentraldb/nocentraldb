//! A WebSocket middleman in front of a relay, for the tests of NOC-1025:
//! it hands each request the member sends, and each message the relay
//! sends, to the test, which forwards it, answers in the relay's place,
//! changes it or closes the connection.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use ncdb_core::cbor::{self, Key, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

/// What the middleman does with a request of the member.
pub enum Act {
    /// Passes it on to the relay.
    Forward,
    /// Answers the member with this message in the relay's place.
    Answer(Value),
    /// Closes the member's connection, as a relay that went away.
    Close,
}

/// Decides on each request: its connection's number, from 0, and the
/// request.
pub type OnRequest = Arc<dyn Fn(usize, &Value) -> Act + Send + Sync>;
/// Changes each message of the relay: its connection's number and the
/// message.
pub type OnAnswer = Arc<dyn Fn(usize, Value) -> Value + Send + Sync>;

/// The middleman on a free local port.
pub struct Middleman {
    addr: SocketAddr,
    connections: Arc<AtomicUsize>,
}

impl Middleman {
    pub async fn start(target: String, on_request: OnRequest, on_answer: OnAnswer) -> Middleman {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let addr = listener.local_addr().expect("an address");
        let connections = Arc::new(AtomicUsize::new(0));
        let counted = connections.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let n = counted.fetch_add(1, Ordering::SeqCst);
                let (target, on_request, on_answer) =
                    (target.clone(), on_request.clone(), on_answer.clone());
                tokio::spawn(link(stream, target, n, on_request, on_answer));
            }
        });
        Middleman { addr, connections }
    }

    pub fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }

    /// How many connections the member opened.
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

/// The value of key `k` of a message.
pub fn field(value: &Value, k: u64) -> Option<&Value> {
    match value {
        Value::Map(map) => map.get(&Key::Unsigned(k)),
        _ => None,
    }
}

/// Whether the message is of type `kind`.
pub fn is(value: &Value, kind: &str) -> bool {
    matches!(field(value, 1), Some(Value::Text(text)) if text == kind)
}

/// `error {req, code}`, answering `request`.
pub fn error(request: &Value, code: &str) -> Value {
    let mut error = BTreeMap::from([(Key::Unsigned(1), Value::Text("error".into()))]);
    if let Some(req) = field(request, 2) {
        error.insert(Key::Unsigned(2), req.clone());
    }
    error.insert(Key::Unsigned(3), Value::Text(code.into()));
    Value::Map(error)
}

fn decode(text: &str) -> Option<Value> {
    cbor::decode(&ncdb_relay::wire::from_text(text)?).ok()
}

fn encode(value: &Value) -> Message {
    Message::Text(ncdb_relay::wire::to_text(&cbor::encode(value)).into())
}

/// One member's connection through the middleman.
async fn link(
    stream: TcpStream,
    target: String,
    n: usize,
    on_request: OnRequest,
    on_answer: OnAnswer,
) {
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
                    && let Some(request) = decode(text)
                {
                    match on_request(n, &request) {
                        Act::Forward => {}
                        Act::Answer(answer) => {
                            if to_member.send(encode(&answer)).await.is_err() {
                                return;
                            }
                            continue;
                        }
                        Act::Close => {
                            let _ = to_member.close().await;
                            return;
                        }
                    }
                }
                if to_relay.send(message).await.is_err() {
                    return;
                }
            }
            message = from_relay.next() => {
                let Some(Ok(mut message)) = message else { return };
                if let Message::Text(text) = &message
                    && let Some(answer) = decode(text)
                {
                    message = encode(&on_answer(n, answer));
                }
                if to_member.send(message).await.is_err() {
                    return;
                }
            }
        }
    }
}
