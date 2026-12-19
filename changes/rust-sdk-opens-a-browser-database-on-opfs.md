---
type: feature
tickets: [NOC-891]
components: [sdk-rust]
---
## Problem

An app's own Rust crate built for the browser could open its database only in memory. Every reload started a new device, which had to be paired again, and changes no relay had confirmed were lost with the page.

## Use

On wasm32, in a dedicated Web Worker, open the database by name on OPFS. Its keys stay in IndexedDB, so a reload opens the same database and the same device:

```rust
let db = Db::open(OpenOptions::new(LOCK).browser("tasks")).await?;
// ...
drop(db);
nocentraldb::delete_browser_database("tasks").await?;
```

It runs in one tab at a time: while a worker has a browser database open, it holds the origin's storage on OPFS, and another tab's open fails with `StorageFailed`; dropping the last `Db` gives the storage back. A database whose files the browser dropped while it kept the keys fails with `StorageLost`; delete it and open a new one.
