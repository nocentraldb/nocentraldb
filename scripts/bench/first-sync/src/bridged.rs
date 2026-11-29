//! The bridge of the Rust SDK (`nocentraldb::bridge`), the one the
//! TypeScript SDK's worker answers through, driven with CBOR requests.

use nocentraldb::bridge::Bridge;
use nocentraldb::bridge::cbor::{self, Key, Value};

/// The output of an SDK future, which is ready at its first poll: every
/// call finishes on the device; syncing runs on its own thread.
pub fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("an SDK call waited"),
    }
}

pub fn text(s: &str) -> Value {
    Value::Text(s.into())
}

pub fn map(entries: Vec<(&str, Value)>) -> Value {
    Value::Map(
        entries
            .into_iter()
            .map(|(k, v)| (Key::Text(k.into()), v))
            .collect(),
    )
}

pub fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Map(map) => map.get(&Key::Text(name.into())),
        _ => None,
    }
}

pub fn as_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Text(text)) => text.clone(),
        other => panic!("not text: {other:?}"),
    }
}

pub fn as_unsigned(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Unsigned(n)) => *n,
        other => panic!("not a number: {other:?}"),
    }
}

/// A bridge and the id of its next request.
pub struct Bridged {
    bridge: Bridge,
    next: u64,
}

impl Bridged {
    pub fn new() -> Bridged {
        Bridged {
            bridge: Bridge::new(),
            next: 0,
        }
    }

    /// Calls `call` with `args`; its `ok` value, or the error it answered.
    pub fn call(&mut self, call: &str, args: Value) -> Result<Value, String> {
        self.next += 1;
        let request = map(vec![
            ("id", Value::Unsigned(self.next)),
            ("call", text(call)),
            ("args", args),
        ]);
        let answer = cbor::decode(&now(self.bridge.handle(&cbor::encode(&request))))
            .map_err(|_| "an answer that is not CBOR".to_string())?;
        match (field(&answer, "ok"), field(&answer, "error")) {
            (Some(ok), _) => Ok(ok.clone()),
            (_, Some(error)) => Err(format!("{call}: {error:?}")),
            _ => Err(format!("{call}: {answer:?}")),
        }
    }

    /// As [`Bridged::call`], for a call that must succeed.
    pub fn ok(&mut self, call: &str, args: Value) -> Value {
        self.call(call, args).unwrap_or_else(|why| panic!("{why}"))
    }
}
