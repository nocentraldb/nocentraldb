//! The task list of `apps/tasks-rust`, from an app's own crate on the Rust
//! SDK, in a browser (NOC-879). [`tasks`] holds what the app does, through
//! the public SDK only, on every target. On wasm32, `worker` exports it to
//! the JavaScript of a dedicated worker with wasm-bindgen (`web/worker.js`).
//!
//! In a browser the database lives on OPFS, opened with
//! `OpenOptions::browser`, so a reload opens the same device; one tab at a
//! time, since the Rust SDK has no tab handover (RFC 0009, "The Rust SDK";
//! NOC-891).

pub mod tasks;

#[cfg(target_arch = "wasm32")]
mod worker;
