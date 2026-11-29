---
type: feature
tickets: [NOC-672]
components: [sdk-rust, sdk-ts]
---
## Problem

A Tauri app could keep a database only in its WebView, as a browser page does. On Linux, WebKitGTK has no OPFS sync access handle, so a Tauri app there could not open a database at all.

## Use

The core runs natively in the app's Rust process, on native SQLite and the platform keystore (RFC 0020). Add the crate `tauri-plugin-nocentraldb` on the Rust side:

```rust
tauri::Builder::default().plugin(tauri_plugin_nocentraldb::init())
```

Grant `nocentraldb:default` to the app's window in a capability. Then open the database in the page with `core: tauri()` from `@nocentraldb/sdk/tauri`:

```ts
const db = await nc.open({ model, lock, name: "tasks", core: tauri() });
```

All windows share one database per name. The plugin answers only the app's own pages. It refuses a page of another SDK release with `invalidValue`. The guide `docs/getting-started-tauri.md` walks through it. It runs on Linux, macOS and Windows, and not yet on Android or iOS. The native core has no rich text yet.
