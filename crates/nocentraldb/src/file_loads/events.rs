//! `db.files().subscribe()`: the stream of the loads that finish or fail
//! (RFC 0022, "What the app's cache needs").

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_core::Stream;

use super::FileEvent;
use crate::db::{Inner, lock};
use crate::handle::Shared;
use crate::stored_file::DbFiles;

/// How many load events the database recorded, which
/// [`DbFiles::subscribe`] follows.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Count(u64);

impl crate::sync::Same for Count {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

impl DbFiles<'_> {
    /// Reports each load of a stored file that finishes or fails from now
    /// on, in every space, with the file's new state. Dropping the stream
    /// stops it.
    pub fn subscribe(&self) -> impl Stream<Item = FileEvent> + Unpin + use<> {
        let inner = self.db.inner.clone();
        let next = lock(&inner).loads.next();
        let counts = crate::sync::follow(&inner, |inner: &Inner| Count(inner.loads.next()));
        Events {
            inner,
            counts: Box::pin(counts),
            next,
            ready: VecDeque::new(),
        }
    }
}

/// The stream of [`DbFiles::subscribe`].
struct Events<C> {
    inner: Shared,
    counts: Pin<Box<C>>,
    next: u64,
    ready: VecDeque<FileEvent>,
}

impl<C: Stream<Item = Count>> Stream for Events<C> {
    type Item = FileEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<FileEvent>> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Poll::Ready(Some(event));
            }
            match self.counts.as_mut().poll_next(cx) {
                Poll::Ready(Some(_)) => {
                    let inner = lock(&self.inner);
                    let loads = &inner.loads;
                    let from = self.next.max(loads.first);
                    let new: Vec<FileEvent> = loads
                        .events
                        .iter()
                        .skip(usize::try_from(from - loads.first).unwrap_or(usize::MAX))
                        .cloned()
                        .collect();
                    let next = loads.next();
                    drop(inner);
                    self.next = next;
                    self.ready.extend(new);
                }
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}
