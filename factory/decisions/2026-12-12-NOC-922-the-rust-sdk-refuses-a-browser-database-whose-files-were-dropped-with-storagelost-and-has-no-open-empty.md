# 2026-12-12 · NOC-922 · The Rust SDK refuses a browser database whose files were dropped with storageLost, and has no open-empty option

- Decided by: Carsten, 2026-12-12, on NOC-922 (Q2 A, as recommended)
- Why: a database whose files the browser dropped while IndexedDB kept its keys would otherwise open an empty copy under the old keys and lose every change no relay confirmed without a word. The open refuses with `storageLost`, as NOC-445 does in TypeScript. The Rust SDK gets no `ifStorageLost`: the app deletes the database and opens a new one, which is a new device.
- Instead of: an option such as `OpenOptions::if_storage_lost(...)` that opens an empty copy under the same member key (B).
- Topics: sdk-rust, browser, storage, errors, rfc-0009
