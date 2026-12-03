//! How the worker's core forwards a database's fold events to the
//! worker's listener (NOC-176), until the database closes.
//!
//! The loop yields to the JavaScript event loop on every turn whose
//! events were ready at once (NOC-776). A followed value that changed on
//! every look kept them ready without end (NOC-742), and the worker's
//! reads and `db.close()`, which come as messages, never got a turn. A
//! turn that waited for its events already gave the worker its turns
//! while it waited, so it delivers at once: the notify path after a write
//! takes no extra step.

use std::future::Future;
use std::task::Poll;

use wasm_bindgen::JsCast;

use nocentraldb::bridge::Events;

/// Where [`forward`] reads events: a database's [`Events`], or a test's
/// stand-in for them.
pub(crate) trait Source {
    /// Ready once there is something to take, or the source closed.
    fn wait(&self) -> impl Future<Output = ()> + 'static;
    /// Whether the source closed; it then gives nothing more.
    fn is_closed(&self) -> bool;
    /// The events since the last take, in order.
    fn take(&self) -> Vec<Vec<u8>>;
}

impl Source for Events {
    fn wait(&self) -> impl Future<Output = ()> + 'static {
        Events::wait(self)
    }

    fn is_closed(&self) -> bool {
        Events::is_closed(self)
    }

    fn take(&self) -> Vec<Vec<u8>> {
        Events::take(self)
    }
}

/// Gives each event of `source` to `deliver` until the source closes.
pub(crate) async fn forward<S: Source>(source: S, mut deliver: impl FnMut(&[u8])) {
    loop {
        if !waited(source.wait()).await {
            next_task().await;
        }
        if source.is_closed() {
            return;
        }
        for bytes in source.take() {
            deliver(&bytes);
        }
    }
}

/// Runs `future` to its end: whether it waited on the way.
async fn waited(future: impl Future<Output = ()>) -> bool {
    let mut future = std::pin::pin!(future);
    let mut waited = false;
    std::future::poll_fn(move |cx| match future.as_mut().poll(cx) {
        Poll::Ready(()) => Poll::Ready(waited),
        Poll::Pending => {
            waited = true;
            Poll::Pending
        }
    })
    .await
}

/// Ready in a task of the JavaScript event loop after the messages that
/// came before it: a timer of no delay, which the worker's global scope
/// and Node both have. Ready at once where there is no `setTimeout`, so
/// the loop goes on rather than stops.
async fn next_task() {
    let global = js_sys::global();
    let Ok(set_timeout) = js_sys::Reflect::get(&global, &"setTimeout".into()) else {
        return;
    };
    let Ok(set_timeout) = set_timeout.dyn_into::<js_sys::Function>() else {
        return;
    };
    let due = js_sys::Promise::new(&mut |resolve, _| {
        let _ = set_timeout.call2(&global, &resolve, &0.into());
    });
    let _ = wasm_bindgen_futures::JsFuture::from(due).await;
}

#[cfg(test)]
mod tests;
