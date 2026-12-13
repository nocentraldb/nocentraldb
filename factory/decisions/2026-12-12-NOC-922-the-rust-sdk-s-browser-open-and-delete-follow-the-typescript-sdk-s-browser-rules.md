# 2026-12-12 · NOC-922 · The Rust SDK's browser open and delete follow the TypeScript SDK's browser rules

- Decided by: Carsten, 2026-12-12, on NOC-922 (Q4 A, as recommended)
- Why: one core, the same rules on every SDK. (a) The delete follows `nc.deleteDatabase`'s rules for a browser database: the name rule, a closed database only, and changes no relay confirmed refused unless discarded. (b) The open and the delete run in a dedicated Web Worker, and on the page's main thread fail with `invalidValue`. (c) `browser(name)` together with `path`, `key_file` or `in_memory()` is `invalidValue`. (d) Without OPFS the open fails with `storageUnavailable`, as NOC-347 decides for `nc.open`. (e) The Rust SDK has no page side, so the app's own page asks the browser for persistent storage with `navigator.storage.persist()`, which a worker cannot.
- Instead of: leaving these refusals out of RFC 0009, so developers would not learn them before they meet them.
- Topics: sdk-rust, browser, errors, rfc-0009
