//! The export answers the bridge's requests, natively and on wasm32.

// On wasm32, wasm-bindgen-test runs only #[wasm_bindgen_test] functions;
// this routes #[test] there, so these tests run on both targets.
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_test::wasm_bindgen_test as test;

use nocentraldb::bridge::cbor::{self, Key, Value};

use super::Core;

const LOCK: &str = include_str!("../../nocentraldb/tests/model/model.lock.json");

fn map(entries: &[(&str, Value)]) -> Value {
    Value::Map(
        entries
            .iter()
            .map(|(k, v)| (Key::Text((*k).into()), v.clone()))
            .collect(),
    )
}

fn now<F: std::future::Future>(future: F) -> F::Output {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut cx) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("a call waited"),
    }
}

fn request(id: u64, call: &str, args: Value) -> Vec<u8> {
    cbor::encode(&map(&[
        ("id", Value::Unsigned(id)),
        ("call", Value::Text(call.into())),
        ("args", args),
    ]))
}

#[test]
fn the_core_opens_a_database_in_memory_and_creates_a_space() {
    let core = Core::new();
    let open = map(&[
        ("lock", Value::Text(LOCK.into())),
        ("inMemory", Value::Bool(true)),
    ]);
    let answer = cbor::decode(&now(core.answer(request(1, "open", open)))).unwrap();
    let Value::Map(answer) = answer else { panic!() };
    assert_eq!(
        answer.get(&Key::Text("id".into())),
        Some(&Value::Unsigned(1))
    );
    let Some(Value::Map(ok)) = answer.get(&Key::Text("ok".into())) else {
        panic!("{answer:?}")
    };
    assert!(ok.contains_key(&Key::Text("sync".into())), "{ok:?}");

    let answer = cbor::decode(&now(core.answer(request(2, "spaces.create", map(&[]))))).unwrap();
    let Value::Map(answer) = answer else { panic!() };
    let Some(Value::Text(space)) = answer.get(&Key::Text("ok".into())) else {
        panic!("{answer:?}")
    };
    assert_eq!(space.len(), 32);
}

#[test]
fn a_call_before_open_answers_closed() {
    let core = Core::new();
    let answer = cbor::decode(&now(core.answer(request(5, "spaces.list", map(&[]))))).unwrap();
    let Value::Map(answer) = answer else { panic!() };
    let Some(Value::Map(error)) = answer.get(&Key::Text("error".into())) else {
        panic!("{answer:?}")
    };
    assert_eq!(
        error.get(&Key::Text("code".into())),
        Some(&Value::Text("closed".into()))
    );
}

// The worker forwards the fold events of the database the core opened
// (NOC-176): the core gives them once open, and gives none before.
#[test]
fn the_core_gives_the_events_of_the_open_database() {
    let core = Core::new();
    assert!(core.events().is_none(), "no database yet");
    let open = map(&[
        ("lock", Value::Text(LOCK.into())),
        ("inMemory", Value::Bool(true)),
    ]);
    now(core.answer(request(1, "open", open)));
    let events = core.events().expect("the open database's events");
    now(core.answer(request(2, "spaces.create", map(&[]))));
    let first = core.events().expect("still open");
    assert!(
        first.same(&events),
        "the same feed while the database is open"
    );
    now(core.answer(request(3, "close", map(&[]))));
    assert!(events.is_closed());
}

/// Whether `bytes` is a `spaces` event that lists `space`.
fn lists(bytes: &[u8], space: &str) -> bool {
    let Ok(Value::Map(event)) = cbor::decode(bytes) else {
        return false;
    };
    let named = event.get(&Key::Text("event".into())) == Some(&Value::Text("spaces".into()));
    let Some(Value::Array(spaces)) = event.get(&Key::Text("spaces".into())) else {
        return false;
    };
    named
        && spaces.iter().any(|entry| match entry {
            Value::Map(entry) => {
                entry.get(&Key::Text("id".into())) == Some(&Value::Text(space.into()))
            }
            _ => false,
        })
}

#[test]
fn an_event_that_waited_reaches_the_listener_before_the_next_answer() {
    let core = Core::new();
    let open = map(&[
        ("lock", Value::Text(LOCK.into())),
        ("inMemory", Value::Bool(true)),
    ]);
    now(core.answer(request(1, "open", open)));
    now(core.answer(request(2, "spaces.follow", map(&[]))));
    core.events().unwrap().take();
    // A new space: its spaces event waits, as one a sync folded would.
    let created = cbor::decode(&now(core.answer(request(3, "spaces.create", map(&[]))))).unwrap();
    let Value::Map(created) = created else {
        panic!()
    };
    let Some(Value::Text(space)) = created.get(&Key::Text("ok".into())).cloned() else {
        panic!("{created:?}")
    };

    let mut delivered = Vec::new();
    now(
        core.answer_after_events(request(4, "spaces.list", map(&[])), |bytes| {
            delivered.push(bytes.to_vec())
        }),
    );
    assert!(
        delivered.iter().any(|bytes| lists(bytes, &space)),
        "the spaces event came before the answer"
    );
    // Taken once: the forward loop finds nothing more of it.
    assert!(
        !core
            .events()
            .unwrap()
            .take()
            .iter()
            .any(|bytes| lists(bytes, &space)),
        "delivered once"
    );
}

/// The name of the event `bytes` holds, if it is one.
fn event_name(bytes: &[u8]) -> Option<String> {
    let Ok(Value::Map(event)) = cbor::decode(bytes) else {
        return None;
    };
    match event.get(&Key::Text("event".into())) {
        Some(Value::Text(name)) => Some(name.clone()),
        _ => None,
    }
}

/// The sync status and the durability a write changes reach the listener
/// before its answer (NOC-1098): a page that reads `db.sync.current()`
/// when the write resolves already counts it.
#[test]
fn the_reports_a_write_changes_reach_the_listener_before_its_answer() {
    let core = Core::new();
    let open = map(&[
        ("lock", Value::Text(LOCK.into())),
        ("inMemory", Value::Bool(true)),
    ]);
    now(core.answer(request(1, "open", open)));
    let created = cbor::decode(&now(core.answer(request(2, "spaces.create", map(&[]))))).unwrap();
    let Value::Map(created) = created else {
        panic!()
    };
    let space = created.get(&Key::Text("ok".into())).cloned().unwrap();
    core.events().unwrap().take();

    let op = map(&[
        ("op", Value::Text("create".into())),
        ("collection", Value::Text("tasks".into())),
        ("values", map(&[("status", Value::Text("open".into()))])),
    ]);
    let write = request(
        3,
        "write",
        map(&[("space", space), ("ops", Value::Array(vec![op]))]),
    );
    let mut delivered = Vec::new();
    now(core.answer_after_events(write, |bytes| delivered.push(bytes.to_vec())));
    let names: Vec<String> = delivered.iter().filter_map(|b| event_name(b)).collect();
    for kind in ["sync", "durability"] {
        assert!(
            names.iter().any(|name| name == kind),
            "the {kind} event came before the answer: {names:?}"
        );
    }
}
