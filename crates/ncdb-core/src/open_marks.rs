//! Marks of the steps of an open, for measuring where an open's time goes
//! (NOC-693). Two things see them, and nothing else does:
//!
//! - in a browser worker whose global `__ncdbOpenMarks` is an array, each
//!   mark pushes `[name, performance.now()]` onto it, as
//!   scripts/sdk-browser/measure-reopen.mjs sets it in its copy of the
//!   worker; the SDK never sets it;
//! - [`recorded`] gives the names of the marks a call made on this thread,
//!   as the tests read which steps an open ran.
//!
//! Anywhere else a mark does nothing. A mark names a step, never content.

use std::cell::RefCell;

thread_local! {
    /// The marks of the call [`recorded`] runs on this thread, if one runs.
    static RECORDING: RefCell<Option<Vec<&'static str>>> = const { RefCell::new(None) };
}

/// Records that the step `name` ended now.
pub fn mark(name: &'static str) {
    RECORDING.with(|recording| {
        if let Some(marks) = recording.borrow_mut().as_mut() {
            marks.push(name);
        }
    });
    #[cfg(target_arch = "wasm32")]
    browser(name);
}

/// Runs `call` and gives its result with the names of the marks it made,
/// in order.
pub fn recorded<T>(call: impl FnOnce() -> T) -> (T, Vec<&'static str>) {
    let outer = RECORDING.with(|recording| recording.replace(Some(Vec::new())));
    let result = call();
    let marks = RECORDING.with(|recording| recording.replace(outer));
    (result, marks.unwrap_or_default())
}

/// Pushes `[name, performance.now()]` onto the worker's `__ncdbOpenMarks`,
/// when it is an array.
#[cfg(target_arch = "wasm32")]
fn browser(name: &str) {
    use js_sys::{Array, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    let global = js_sys::global();
    let Ok(marks) = Reflect::get(&global, &JsValue::from_str("__ncdbOpenMarks")) else {
        return;
    };
    let Some(marks) = marks.dyn_ref::<Array>() else {
        return;
    };
    let now = Reflect::get(&global, &JsValue::from_str("performance"))
        .ok()
        .and_then(|performance| {
            let now = Reflect::get(&performance, &JsValue::from_str("now")).ok()?;
            js_sys::Function::from(now).call0(&performance).ok()
        })
        .unwrap_or(JsValue::NULL);
    marks.push(&Array::of2(&JsValue::from_str(name), &now));
}
