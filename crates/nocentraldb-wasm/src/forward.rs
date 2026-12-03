//! How the worker's core forwards a database's fold events to the
//! worker's listener (NOC-176), until the database closes.

use std::future::Future;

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
        source.wait().await;
        if source.is_closed() {
            return;
        }
        for bytes in source.take() {
            deliver(&bytes);
        }
    }
}

#[cfg(test)]
mod tests;
