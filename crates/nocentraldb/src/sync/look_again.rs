//! Waking the followers that look again on their own (NOC-921). Another
//! handle of the same database file can record the relay's answers, and
//! no [`Notify`](super::Notify) of this handle announces them, so the
//! public sync stream is woken every [`LOOK_AGAIN`] as well, as the
//! bridge's events are (NOC-914). The wake needs no runtime of the app:
//! natively a thread of the SDK wakes the followers, in the browser a
//! timer on the event loop. It runs only while a follower is held.

use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use super::status::{Slot, slot_lock};

/// How often a follower looks again. Each look reads SQLite's data
/// version once, and the counts only when it changed.
pub(crate) const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The followers that look again, and whether the waking runs.
struct Looking {
    slots: Vec<Weak<Slot>>,
    running: bool,
}

static LOOKING: Mutex<Looking> = Mutex::new(Looking {
    slots: Vec::new(),
    running: false,
});

fn looking() -> MutexGuard<'static, Looking> {
    LOOKING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Wakes the follower of `slot`, while it waits, every [`LOOK_AGAIN`]
/// until it is dropped.
pub(crate) fn register(slot: &Arc<Slot>) {
    let mut looking = looking();
    looking.slots.push(Arc::downgrade(slot));
    if !looking.running {
        looking.running = start();
    }
}

/// Wakes every follower that waits; whether one is still held.
fn tick() -> bool {
    let mut looking = looking();
    looking.slots.retain(|slot| slot.strong_count() > 0);
    let wakers: Vec<_> = looking
        .slots
        .iter()
        .filter_map(|slot| {
            let slot = slot.upgrade()?;
            let waker = slot_lock(&slot).take();
            waker
        })
        .collect();
    looking.running = !looking.slots.is_empty();
    let running = looking.running;
    drop(looking);
    wakers.into_iter().for_each(|waker| waker.wake());
    running
}

/// Starts the waking on a thread of its own; whether it started.
#[cfg(not(target_arch = "wasm32"))]
fn start() -> bool {
    std::thread::Builder::new()
        .name("nocentraldb-look-again".into())
        .spawn(|| {
            loop {
                std::thread::sleep(LOOK_AGAIN);
                if !tick() {
                    return;
                }
            }
        })
        .is_ok()
}

/// Starts the waking on the event loop.
#[cfg(target_arch = "wasm32")]
fn start() -> bool {
    wasm_bindgen_futures::spawn_local(async {
        loop {
            super::time::sleep(LOOK_AGAIN).await;
            if !tick() {
                return;
            }
        }
    });
    true
}
