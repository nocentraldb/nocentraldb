//! The Secret Service store of `keyring-core` on Linux, on `secret-service`
//! 6 and `zbus` 6 (NOC-408): the adapter of upstream pull request
//! open-source-cooperative/zbus-secret-service-keyring-store#39 (head
//! 9c08ee2), carried here until a release of that crate is on zbus 6.
//!
//! It keeps an entry as `zbus-secret-service-keyring-store` 1.0.1 kept it:
//! an item in the `default` collection, found by the attributes `service`
//! and `username` (and `target` when one is given), labelled
//! `keyring:{user}@{service}`, its bytes set with `set_secret` as
//! `application/octet-stream`. So an entry the earlier store wrote reads back
//! unchanged, and the earlier store reads what this one writes
//! (`compat_tests.rs`).
//!
//! `cred.rs`, `errors.rs`, `service.rs` and `store.rs` are the upstream files
//! of that commit, with `crate::` paths made `super::`, and without the
//! methods the SDK never calls: reading and setting an item's label, an
//! item's path, deleting a target collection, and a store made from a
//! configuration. The upstream crate's documentation describes the rest.
//!
//! Copyright (c) 2016 keyring Developers. Used under the MIT licence, whose
//! notice is in `LICENSE-MIT` beside this file; upstream is licensed
//! MIT OR Apache-2.0.

pub(crate) mod cred;
pub(crate) mod errors;
mod service;
pub(crate) mod store;

pub(crate) use store::Store;

#[cfg(test)]
mod compat_tests;
