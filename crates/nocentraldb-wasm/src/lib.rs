//! The core of `@nocentraldb/sdk` in the browser (NOC-176): the Rust SDK
//! compiled to WebAssembly, with one export, [`Core`], that the package's
//! worker calls with each bridge request, CBOR bytes, and that answers
//! with the bridge's CBOR answer (`nocentraldb::bridge`). It also gives
//! the worker the open database's fold events, which the SDK's
//! subscriptions re-run on. The crate is
//! never published; the package ships the module built from it (Carsten,
//! 2026-11-12, NOC-274, point 1).

#[cfg(target_arch = "wasm32")]
mod forward;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::rc::Rc;

use nocentraldb::bridge::{Answered, Bridge, Events};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::wasm_bindgen;

/// The worker's core: one bridge, and at most one open database.
#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
pub struct Core {
    bridge: Rc<RefCell<Option<Bridge>>>,
    /// The fold events the core forwards, of the database it opened last.
    #[cfg(target_arch = "wasm32")]
    events: Rc<RefCell<Option<Events>>>,
    /// Who gets the events: the worker's callback.
    #[cfg(target_arch = "wasm32")]
    listener: Rc<RefCell<Option<js_sys::Function>>>,
}

impl Default for Core {
    fn default() -> Core {
        Core::new()
    }
}

impl Core {
    /// The answer to `request`. The worker sends one request at a time, so
    /// the bridge is free; a request that arrives while another is
    /// answered is refused rather than run at once.
    pub async fn answer(&self, request: Vec<u8>) -> Vec<u8> {
        answer(self.bridge.clone(), request).await.bytes
    }

    /// The answer to `request`, as [`Core::answer`] gives it, after giving
    /// `deliver` each fold event that waited when it came (NOC-1102), and
    /// then, for a call that may change one, the reports it changed
    /// (NOC-1098; the bridge's `order` module names the calls that
    /// cannot): a change folded before a call reaches the page before an
    /// answer that knows it, and a write resolves with the counts that hold
    /// it. The events are taken from the database's queue, which the
    /// forward loop takes from too, so none is delivered twice; the other
    /// events the call causes follow its answer through that loop.
    pub async fn answer_after_events(
        &self,
        request: Vec<u8>,
        mut deliver: impl FnMut(&[u8]),
    ) -> Vec<u8> {
        if let Some(events) = self.events() {
            for bytes in events.take() {
                deliver(&bytes);
            }
        }
        let answered = answer(self.bridge.clone(), request).await;
        if answered.may_change_reports
            && let Some(events) = self.events()
        {
            for bytes in events.take_reports() {
                deliver(&bytes);
            }
        }
        answered.bytes
    }

    /// The fold events of the open database; `None` while none is open.
    pub fn events(&self) -> Option<Events> {
        self.bridge.borrow().as_ref().and_then(Bridge::events)
    }

    /// The events of a database opened since the last call, which the
    /// core starts forwarding.
    #[cfg(target_arch = "wasm32")]
    fn new_events(&self) -> Option<Events> {
        let events = self.events()?;
        let mut current = self.events.borrow_mut();
        if current.as_ref().is_some_and(|known| known.same(&events)) {
            return None;
        }
        *current = Some(events.clone());
        Some(events)
    }
}

async fn answer(bridge: Rc<RefCell<Option<Bridge>>>, request: Vec<u8>) -> Answered {
    #[cfg(all(feature = "test-trap", target_arch = "wasm32"))]
    test_trap::trap_on_marker(&request);
    let taken = bridge.borrow_mut().take();
    let Some(mut held) = taken else {
        return Answered {
            bytes: busy(&request),
            may_change_reports: false,
        };
    };
    let answer = held.answer(&request).await;
    *bridge.borrow_mut() = Some(held);
    answer
}

/// A core that traps on a marker value (NOC-499), only with the feature
/// `test-trap`, which the package's build never turns on: the browser test
/// of what follows a trap (scripts/sdk-browser/trap.e2e.test.mjs) writes
/// the marker, and the core traps while it answers that request, as it
/// does when a write runs it out of memory.
#[cfg(all(feature = "test-trap", target_arch = "wasm32"))]
mod test_trap {
    /// The marker, as packages/sdk/testTrap.mjs holds it.
    const TEST_TRAP: &[u8] = b"nocentraldb:test-trap";

    /// Traps when `request` holds the marker.
    pub(crate) fn trap_on_marker(request: &[u8]) {
        if request
            .windows(TEST_TRAP.len())
            .any(|bytes| bytes == TEST_TRAP)
        {
            core::arch::wasm32::unreachable();
        }
    }
}

/// Rich text, which every build holds (build.rs; NOC-640; NOC-461): the
/// bridge answers the editor binding's calls, and the core exports a
/// marker, without which packages/sdk/build.mjs refuses the module, so the
/// package never ships a core without rich text (NOC-606).
#[cfg(ncdb_rich_text)]
mod rich_text {
    /// The marker, as packages/sdk/richText.mjs holds it; exported on
    /// wasm32 only.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    const RICH_TEXT: &str = "nocentraldb:rich-text";

    /// The marker: a core whose bridge answers the editor binding's calls.
    #[cfg(target_arch = "wasm32")]
    #[wasm_bindgen::prelude::wasm_bindgen(js_name = richText)]
    pub fn rich_text() -> String {
        RICH_TEXT.to_owned()
    }
}

/// The answer to a request that came while another was answered.
fn busy(request: &[u8]) -> Vec<u8> {
    use nocentraldb::bridge::cbor::{self, Key, Value};
    let id = match cbor::decode(request) {
        Ok(Value::Map(map)) => match map.get(&Key::Text("id".into())) {
            Some(Value::Unsigned(id)) => *id,
            _ => 0,
        },
        _ => 0,
    };
    let entry = |k: &str, v: Value| (Key::Text(k.into()), v);
    cbor::encode(&Value::Map(
        [
            entry("id", Value::Unsigned(id)),
            entry(
                "error",
                Value::Map(
                    [
                        entry("code", Value::Text("invalidValue".into())),
                        entry(
                            "message",
                            Value::Text("a request came before the last one was answered".into()),
                        ),
                    ]
                    .into(),
                ),
            ),
        ]
        .into(),
    ))
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
impl Core {
    /// A core with no database open.
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen(constructor))]
    pub fn new() -> Core {
        Core {
            bridge: Rc::new(RefCell::new(Some(Bridge::new()))),
            #[cfg(target_arch = "wasm32")]
            events: Rc::new(RefCell::new(None)),
            #[cfg(target_arch = "wasm32")]
            listener: Rc::new(RefCell::new(None)),
        }
    }

    /// Answers `request`: a promise of the answer's bytes, a `Uint8Array`.
    /// When the request opened a database, the core starts giving its
    /// fold events to the listener.
    #[cfg(target_arch = "wasm32")]
    pub fn handle(&self, request: Vec<u8>) -> js_sys::Promise {
        let core = Core {
            bridge: self.bridge.clone(),
            events: self.events.clone(),
            listener: self.listener.clone(),
        };
        wasm_bindgen_futures::future_to_promise(async move {
            // The events that waited go to the listener first (NOC-1102).
            let listener = core.listener.clone();
            let bytes = core
                .answer_after_events(request, |bytes| deliver(&listener, bytes))
                .await;
            if let Some(events) = core.new_events() {
                wasm_bindgen_futures::spawn_local(forward(events, core.listener.clone()));
            }
            Ok(js_sys::Uint8Array::from(bytes.as_slice()).into())
        })
    }

    /// Closes the open database and gives its OPFS handles back, before
    /// the worker ends (NOC-352): whether they are free. The worker calls
    /// it once every request is answered.
    #[cfg(target_arch = "wasm32")]
    pub fn release(&self) -> bool {
        *self.events.borrow_mut() = None;
        match self.bridge.borrow_mut().as_mut() {
            Some(bridge) => bridge.release(),
            None => false,
        }
    }

    /// Gives every fold event, a `Uint8Array` of CBOR, to `listener`.
    #[cfg(target_arch = "wasm32")]
    pub fn listen(&self, listener: js_sys::Function) {
        *self.listener.borrow_mut() = Some(listener);
    }
}

/// Gives the events of one database to the listener until it closes.
#[cfg(target_arch = "wasm32")]
async fn forward(events: Events, listener: Rc<RefCell<Option<js_sys::Function>>>) {
    forward::forward(events, |bytes| deliver(&listener, bytes)).await;
}

/// Gives one event to the listener, if there is one.
#[cfg(target_arch = "wasm32")]
fn deliver(listener: &Rc<RefCell<Option<js_sys::Function>>>, bytes: &[u8]) {
    if let Some(listener) = listener.borrow().as_ref() {
        let bytes = js_sys::Uint8Array::from(bytes);
        // A listener that throws loses this event, not the next ones.
        let _ = listener.call1(&wasm_bindgen::JsValue::NULL, &bytes);
    }
}
