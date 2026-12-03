//! The forwarding loop gives the worker's other calls a turn (NOC-776):
//! a followed value that changes on every look keeps its events ready
//! without end, as a provisional erasure's age did (NOC-742), and a read
//! or a `db.close()`, which reach the worker as messages, must still run.

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test as test;

use super::{Source, forward};

/// The looks after which the stand-in closes by itself, so that a loop
/// that never yields ends the test rather than hangs it.
const LIMIT: u32 = 1_000;

/// How long one look takes: a turn of more than 1 ms froze the worker
/// (NOC-742).
const LOOK_MS: f64 = 1.0;

/// How long a read or a close may wait for its turn.
const BOUND_MS: f64 = 250.0;

/// A source whose followed value changes on every look: always ready.
#[derive(Clone, Default)]
struct Restless {
    looks: Rc<Cell<u32>>,
    closed: Rc<Cell<bool>>,
}

impl Source for Restless {
    fn wait(&self) -> impl Future<Output = ()> + 'static {
        std::future::ready(())
    }

    fn is_closed(&self) -> bool {
        self.closed.get() || self.looks.get() >= LIMIT
    }

    fn take(&self) -> Vec<Vec<u8>> {
        let start = js_sys::Date::now();
        while js_sys::Date::now() - start < LOOK_MS {}
        self.looks.set(self.looks.get() + 1);
        vec![vec![0]]
    }
}

/// Ready once a timer of `ms` ran: after a message the worker got then.
fn timer(ms: i32) -> JsFuture {
    let global = js_sys::global();
    let set_timeout: js_sys::Function = js_sys::Reflect::get(&global, &"setTimeout".into())
        .unwrap()
        .unchecked_into();
    JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
        set_timeout.call2(&global, &resolve, &ms.into()).unwrap();
    }))
}

/// Runs `then` as a message the worker gets now would run; the returned
/// cell holds the milliseconds it waited, once it ran.
fn message(then: impl FnOnce() + 'static) -> Rc<Cell<Option<f64>>> {
    let waited = Rc::new(Cell::new(None));
    let sent = js_sys::Date::now();
    let record = waited.clone();
    // The timer is set now, as the message's task is queued now.
    let due = timer(0);
    wasm_bindgen_futures::spawn_local(async move {
        let _ = due.await;
        record.set(Some(js_sys::Date::now() - sent));
        then();
    });
    waited
}

#[test]
async fn a_read_gets_a_turn_while_a_followed_value_changes_on_every_look() {
    let source = Restless::default();
    let looks = source.looks.clone();
    let looks_at_read = Rc::new(Cell::new(None));
    let seen = looks_at_read.clone();
    let looks_then = looks.clone();
    let read = message(move || seen.set(Some(looks_then.get())));
    let delivered = Rc::new(Cell::new(0u32));
    let count = delivered.clone();
    let closer = source.closed.clone();
    let looks_now = looks.clone();
    // Closes once the read ran, or at the limit.
    wasm_bindgen_futures::spawn_local(async move {
        while looks_at_read.get().is_none() && looks_now.get() < LIMIT {
            let _ = timer(0).await;
        }
        closer.set(true);
    });
    forward(source, move |_| count.set(count.get() + 1)).await;
    let _ = timer(0).await;
    let waited = read.get().expect("the read ran");
    assert!(
        waited < BOUND_MS,
        "the read waited {waited} ms for its turn, after {} looks",
        looks.get()
    );
    assert!(looks.get() < LIMIT, "the loop ran to the limit");
    assert_eq!(delivered.get(), looks.get(), "every look's event delivered");
}

#[test]
async fn a_close_gets_a_turn_while_a_followed_value_changes_on_every_look() {
    let source = Restless::default();
    let looks = source.looks.clone();
    let closer = source.closed.clone();
    let close = message(move || closer.set(true));
    let started = js_sys::Date::now();
    forward(source, |_| {}).await;
    let took = js_sys::Date::now() - started;
    let waited = close.get().expect("the close ran before the loop ended");
    assert!(
        waited < BOUND_MS,
        "the close waited {waited} ms for its turn"
    );
    assert!(
        looks.get() < LIMIT,
        "the loop ran to the limit, {took} ms, and the close came after it"
    );
}
