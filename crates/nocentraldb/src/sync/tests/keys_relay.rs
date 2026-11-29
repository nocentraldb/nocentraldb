//! A WebSocket middleman in front of a relay that changes how `keys` is
//! answered and forwards every other message as it is: as a relay from
//! before RFC 0007 widened `keys` answers, or as a relay that stops each
//! answer after one entry, as a backend bound may (NOC-658).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use ncdb_core::cbor::{self, Key, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

/// How the middleman answers `keys`.
#[derive(Clone, Copy, Debug)]
pub enum Keys {
    /// With `malformed`, as a relay that reads `keys` as `{req, space}`
    /// alone answers a request with more fields.
    Malformed,
    /// With the relay's answer less `members` and `next`: the envelopes
    /// and the chain alone, as RFC 0007 answered before.
    WithoutMembers,
    /// With the relay's first entry only, and `next` at its position while
    /// more entries remain.
    OneEntryEach,
}

/// The middleman on a free local port.
pub struct KeysRelay {
    addr: std::net::SocketAddr,
    asked: Arc<AtomicUsize>,
}

impl KeysRelay {
    /// A middleman in front of the relay at `target`.
    pub async fn start(target: String, keys: Keys) -> KeysRelay {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let addr = listener.local_addr().expect("an address");
        let asked = Arc::new(AtomicUsize::new(0));
        let counted = asked.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(link(stream, target.clone(), keys, counted.clone()));
            }
        });
        KeysRelay { addr, asked }
    }

    pub fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }

    /// How many `keys` requests reached the middleman.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

fn decode(text: &str) -> Option<Value> {
    cbor::decode(&ncdb_relay::wire::from_text(text)?).ok()
}

fn encode(value: &Value) -> Message {
    Message::Text(ncdb_relay::wire::to_text(&cbor::encode(value)).into())
}

fn field(value: &Value, k: u64) -> Option<&Value> {
    match value {
        Value::Map(map) => map.get(&Key::Unsigned(k)),
        _ => None,
    }
}

fn is_keys(value: &Value) -> bool {
    matches!(field(value, 1), Some(Value::Text(kind)) if kind == "keys")
}

/// The position of an entry of an answer.
fn position(entry: &Value) -> u64 {
    match field(entry, 1) {
        Some(Value::Unsigned(position)) => *position,
        _ => panic!("an entry without its position"),
    }
}

/// The relay's answer to `keys`, as `keys` says.
fn rewrite(answer: Value, keys: Keys) -> Value {
    let Value::Map(mut map) = answer else {
        return answer;
    };
    match keys {
        Keys::Malformed => {}
        Keys::WithoutMembers => {
            map.remove(&Key::Unsigned(6));
            map.remove(&Key::Unsigned(7));
        }
        Keys::OneEntryEach => {
            let lists = [4, 5, 6].map(|k| match map.get(&Key::Unsigned(k)) {
                Some(Value::Array(items)) => items.clone(),
                _ => Vec::new(),
            });
            let count: usize = lists.iter().map(Vec::len).sum();
            let first = lists
                .iter()
                .enumerate()
                .flat_map(|(list, items)| items.iter().map(move |item| (list, item)))
                .min_by_key(|(_, item)| position(item));
            if let Some((list, item)) = first {
                let more = count > 1 || map.contains_key(&Key::Unsigned(7));
                let at = position(item);
                let item = item.clone();
                for (n, k) in [4u64, 5, 6].into_iter().enumerate() {
                    let kept = if n == list {
                        vec![item.clone()]
                    } else {
                        Vec::new()
                    };
                    map.insert(Key::Unsigned(k), Value::Array(kept));
                }
                if more {
                    map.insert(Key::Unsigned(7), Value::Unsigned(at));
                }
            }
        }
    }
    Value::Map(map)
}

/// One member's connection through the middleman.
async fn link(stream: TcpStream, target: String, keys: Keys, asked: Arc<AtomicUsize>) {
    let Ok(member) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let Ok((relay, _)) = tokio_tungstenite::connect_async(target.as_str()).await else {
        return;
    };
    let (mut to_member, mut from_member) = member.split();
    let (mut to_relay, mut from_relay) = relay.split();
    let pending = Arc::new(std::sync::Mutex::new(std::collections::BTreeSet::new()));
    loop {
        tokio::select! {
            message = from_member.next() => {
                let Some(Ok(message)) = message else { return };
                if let Message::Text(text) = &message
                    && let Some(request) = decode(text)
                    && is_keys(&request)
                {
                    asked.fetch_add(1, Ordering::SeqCst);
                    let req = field(&request, 2).cloned();
                    if let Keys::Malformed = keys {
                        let mut error = std::collections::BTreeMap::new();
                        error.insert(Key::Unsigned(1), Value::Text("error".into()));
                        if let Some(req) = req {
                            error.insert(Key::Unsigned(2), req);
                        }
                        error.insert(Key::Unsigned(3), Value::Text("malformed".into()));
                        if to_member.send(encode(&Value::Map(error))).await.is_err() {
                            return;
                        }
                        continue;
                    }
                    if let Some(Value::Unsigned(req)) = req {
                        pending.lock().unwrap().insert(req);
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
                    && is_keys(&answer)
                    && let Some(Value::Unsigned(req)) = field(&answer, 2)
                    && pending.lock().unwrap().remove(req)
                {
                    message = encode(&rewrite(answer, keys));
                }
                if to_member.send(message).await.is_err() {
                    return;
                }
            }
        }
    }
}
