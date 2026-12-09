//! The task list of `apps/tasks-rust`, from an app's own crate on the Rust
//! SDK, in a browser (NOC-879). [`tasks`] holds what the app does, through
//! the public SDK only, on every target. On wasm32, `worker` exports it to
//! the JavaScript of a dedicated worker with wasm-bindgen (`web/worker.js`).
//!
//! The database lives in memory: the Rust SDK opens no browser database on
//! OPFS for an app (RFC 0009, "storageLost"; NOC-274, point 1), so a
//! reload starts empty, and the copy comes back from the relay.

pub mod tasks;

#[cfg(target_arch = "wasm32")]
mod worker;
