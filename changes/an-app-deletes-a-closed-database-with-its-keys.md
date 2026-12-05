---
type: feature
tickets: [NOC-531]
components: [sdk-ts, sdk-rust, core]
---
## Problem
An app that imported data into a new database and failed could not throw the database away before it synced, and signing out or deleting an account left the database and its key on the device, a keychain entry included. An app's CI on macOS wrote a keychain entry for every database its Tauri app opened and left it behind.

## Use
Close the database, then delete it with its key:

```ts
await db.close();
await nc.deleteDatabase({ name: "import" });                 // in a browser
await nc.deleteDatabase({ name: "import", core: tauri() });  // in a Tauri app
```

```rust
nocentraldb::delete_database("./data").await?;
```

A database that never reached a relay, or whose changes a relay has all confirmed, is deleted. One that holds changes no relay confirmed fails with `invalidValue`, unless the app passes `discardUnconfirmed: true` (`DeleteDatabase { discard_unconfirmed: true, .. }` with `delete_database_with` in Rust) and accepts that those changes are lost. An open database fails with `invalidValue`. In a Tauri app's CI, `Builder::key_files(dir)` keeps the keys in files instead of the keychain.
