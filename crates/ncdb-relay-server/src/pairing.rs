//! The sweep of lapsed pairing requests and waits (RFC 0019, "How long a
//! request lives"): the relay deletes each one once its 10 minutes are
//! over, by the relay core's clock, and the devices that follow its
//! mailbox learn that an open request closed with the reason `"lapsed"`. A
//! wait is never shown to them, so it lapses without a word.

use std::sync::Arc;
use std::time::Duration;

use ncdb_relay::store::TokenUrls;
use ncdb_relay::store::pairing::PairingStore;
use ncdb_relay::wire::{self, Closed};

use crate::connection::{Shared, blocking};

/// Sweeps every `every` until the task is stopped. A sweep the backend
/// fails is tried again at the next turn: the relay core reads a lapsed
/// request as gone already.
pub(crate) async fn sweep<S: TokenUrls + PairingStore + 'static>(
    shared: Arc<Shared<S>>,
    every: Duration,
) {
    let mut ticks = tokio::time::interval(every);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        let relay = shared.relay.clone();
        let Ok(lapsed) = blocking(async move { relay.sweep_pairings().await }).await else {
            continue;
        };
        for lapsed in lapsed.into_iter().filter(|l| l.open && !l.wait) {
            let closed = wire::pairing_closed(lapsed.id, Closed::Lapsed);
            shared.hub.to_followers(lapsed.identity, &closed);
        }
    }
}
