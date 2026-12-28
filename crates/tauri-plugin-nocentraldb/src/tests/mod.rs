//! The plugin's tests: its sessions on a directory of their own, without a
//! WebView (`host`), which pages may call it (`origin`), and its commands on
//! Tauri's mock runtime (`commands`).

mod commands;
mod delete;
mod host;
mod origin;
mod pair_agent;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use nocentraldb::bridge::cbor::{self, Key, Value};

use crate::host::Sink;

/// The test model's lock, the one the bridge's own tests use.
pub(super) const LOCK: &str = include_str!("../../../nocentraldb/tests/model/model.lock.json");

/// A directory of its own, removed when dropped.
pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
    pub(super) fn new(name: &str) -> Dir {
        let path = std::env::temp_dir().join(format!(
            "ncdb-tauri-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Dir(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn text(s: &str) -> Value {
    Value::Text(s.into())
}

pub(super) fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(k, v)| (Key::Text((*k).into()), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
}

pub(super) fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Map(map) => map.get(&Key::Text(name.into())),
        _ => None,
    }
}

/// The bytes of the request `id` of `call` with `args`.
pub(super) fn request(id: u64, call: &str, args: Value) -> Vec<u8> {
    cbor::encode(&map(&[
        ("id", Value::Unsigned(id)),
        ("call", text(call)),
        ("args", args),
    ]))
}

/// `open`'s request of a page of this release.
pub(super) fn open_request(name: &str) -> Vec<u8> {
    request(
        1,
        "open",
        map(&[
            ("lock", text(LOCK)),
            ("name", text(name)),
            ("version", text(nocentraldb::bridge::VERSION)),
        ]),
    )
}

/// What a page's channel received, decoded, in order.
#[derive(Clone, Default)]
pub(super) struct Received(Arc<Mutex<Vec<Value>>>);

impl Received {
    pub(super) fn sink(&self) -> Sink {
        let received = self.0.clone();
        Arc::new(move |bytes: Vec<u8>| {
            received
                .lock()
                .unwrap()
                .push(cbor::decode(&bytes).expect("CBOR"));
        })
    }

    pub(super) fn all(&self) -> Vec<Value> {
        self.0.lock().unwrap().clone()
    }

    /// Waits up to 10 s until `ready` holds for what was received.
    pub(super) fn until(&self, ready: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let start = std::time::Instant::now();
        loop {
            let all = self.all();
            if ready(&all) {
                return all;
            }
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "not received in time: {all:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Waits for the answer to the request `id`.
    pub(super) fn answer(&self, id: u64) -> Value {
        let all = self.until(|all| {
            all.iter()
                .any(|v| field(v, "id") == Some(&Value::Unsigned(id)))
        });
        all.into_iter()
            .find(|v| field(v, "id") == Some(&Value::Unsigned(id)))
            .unwrap()
    }
}
