//! The stored-file events the SDK follows through the bridge (NOC-853,
//! part 1): each subscribed file's state, as `fileState` events, and the
//! database's finished loads, as `fileLoaded` events; split from
//! `files.rs`.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};

use futures_core::Stream;
use ncdb_core::cbor::Value;

use super::entries;
use super::files::{Issued, state};
use crate::stored_file::FileState;

type States = Box<dyn Stream<Item = FileState> + Unpin + Send>;
type Loads = Box<dyn Stream<Item = crate::FileEvent> + Unpin + Send>;

/// The file events the SDK follows: each subscribed file's state and the
/// database's loads, with the events taken from them and not yet sent.
#[derive(Clone)]
pub(super) struct Watches(Arc<Mutex<Followed>>);

#[derive(Default)]
pub(super) struct Followed {
    /// Each subscribed file's states, with its size, by space and file id.
    pub(super) files: BTreeMap<(ncdb_core::ids::SpaceId, String), (u64, States)>,
    /// The database's loads, once `files.follow` asked for them.
    pub(super) loads: Option<Loads>,
    /// The events taken from the streams, not yet sent.
    ready: Vec<Value>,
    /// How a loaded file goes to the SDK.
    issued: Issued,
}

impl Watches {
    /// The watches of a database whose files go out through `issued`.
    pub(super) fn new(issued: Issued) -> Watches {
        Watches(Arc::new(Mutex::new(Followed {
            issued,
            ..Followed::default()
        })))
    }

    pub(super) fn guard(&self) -> std::sync::MutexGuard<'_, Followed> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether an event waits; each stream wakes `waker` on its next one.
    pub(super) fn changed(&self, waker: &Waker) -> bool {
        let mut followed = self.guard();
        followed.poll(waker);
        !followed.ready.is_empty()
    }

    /// The events since the last take, in order.
    pub(super) fn take(&self) -> Vec<Value> {
        let mut followed = self.guard();
        followed.poll(Waker::noop());
        std::mem::take(&mut followed.ready)
    }
}

impl Followed {
    /// Moves every event the streams hold into `ready`.
    fn poll(&mut self, waker: &Waker) {
        let mut cx = Context::from_waker(waker);
        let Followed {
            files,
            loads,
            ready,
            issued,
        } = self;
        for ((space, id), (size, states)) in files.iter_mut() {
            while let std::task::Poll::Ready(Some(now)) = Pin::new(&mut *states).poll_next(&mut cx)
            {
                ready.push(entries([
                    ("event", Value::Text("fileState".into())),
                    ("space", Value::Text(crate::id::SpaceId(*space).to_string())),
                    ("file", Value::Text(id.clone())),
                    ("state", state(&now, *size)),
                ]));
            }
        }
        if let Some(stream) = loads {
            while let std::task::Poll::Ready(Some(event)) =
                Pin::new(&mut *stream).poll_next(&mut cx)
            {
                ready.push(entries([
                    ("event", Value::Text("fileLoaded".into())),
                    ("space", Value::Text(event.space.to_string())),
                    ("file", issued.give(&event.file)),
                    ("state", state(&event.state, event.file.size())),
                ]));
            }
        }
    }
}
