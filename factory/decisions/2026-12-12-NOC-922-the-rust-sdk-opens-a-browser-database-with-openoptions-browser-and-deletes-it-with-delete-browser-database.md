# 2026-12-12 · NOC-922 · The Rust SDK opens a browser database with OpenOptions::browser(name) and deletes it with delete_browser_database and delete_browser_database_with

- Decided by: Carsten, 2026-12-12, on NOC-922 (Q1, as recommended)
- Why: `OpenOptions::browser(name)` sits beside `path` and `in_memory`, the other places a database lives. `delete_browser_database(name)` and `delete_browser_database_with(name, DeleteDatabase { discard_unconfirmed, .. })` sit beside the native pair and reuse `DeleteDatabase`, so no new type is added. A `key_file` in it is refused with `invalidValue`, since a browser database keeps its keys in IndexedDB.
- Instead of: `delete_database` taking a browser name, whose path names a directory; a `path` such as `opfs:…`; a new struct `DeleteBrowserDatabase`.
- Topics: sdk-rust, browser, wasm, api, rfc-0009
