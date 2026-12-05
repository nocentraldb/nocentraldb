# tauri-plugin-nocentraldb

NoCentralDB in a [Tauri](https://tauri.app) app ([RFC 0020](https://github.com/nocentraldb/nocentraldb/blob/main/docs/rfc/0020-tauri.md)). The core runs natively in the app's Rust process, on native SQLite and the platform keystore. The app's pages reach it through `@nocentraldb/sdk/tauri`. It runs on Linux, macOS and Windows.

[Getting started in a Tauri app](https://github.com/nocentraldb/nocentraldb/blob/main/docs/getting-started-tauri.md) walks through a whole app.

## Use

Add the plugin in the app's `main`:

```rust
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_nocentraldb::init())
        .run(tauri::generate_context!())
        .expect("the app runs");
}
```

`init()` keeps the databases in `<app data>/nocentraldb/<name>/`. To keep them elsewhere, use `tauri_plugin_nocentraldb::Builder::new().dir(path).build()`. In tests and CI, `Builder::new().key_files(dir)` keeps each database's keys in `dir/<name>.keys` instead of the platform keystore, so a run leaves no keychain entry behind; only the files' permissions protect them, so an app ships without it.

Grant the permission to the windows that open a database, and to no other, in a capability such as `src-tauri/capabilities/default.json`:

```json
{
  "identifier": "default",
  "windows": ["main"],
  "permissions": ["core:default", "nocentraldb:default"]
}
```

In the page:

```ts
import { nc } from "@nocentraldb/sdk";
import { tauri } from "@nocentraldb/sdk/tauri";

const db = await nc.open({ model, lock, name: "tasks", core: tauri() });
```

To delete a database with its keys, as when a person signs out, close it in every window, then:

```ts
await nc.deleteDatabase({ name: "tasks", core: tauri() });
```

A database that holds changes no relay confirmed is refused with `invalidValue`, unless the app passes `discardUnconfirmed: true` (RFC 0009, "Deleting a database").

## Versions

- The crate and `@nocentraldb/sdk` come from one release. A page of another release is refused with `invalidValue`.
- The crate pins `tauri` exactly, at 2.13.0. The app uses that release, and the page uses `@tauri-apps/api` 2.13.0.

## What to know

- **Every granted page reaches every space.** A page that holds `nocentraldb:default` reads and writes every database of the app, with every space its member belongs to.
- **Only the app's own pages.** The plugin answers the bundled frontend, and in a development build the `devUrl`. It refuses a remote page whatever a capability grants.
- **A logger on the IPC sees content.** Content crosses Tauri's IPC in plaintext, inside the app's process. The plugin logs none of it, but a logger you add to Tauri's IPC would see it.
- **The keys stay in the platform keystore:** the Keychain, the Credential Manager, or the Secret Service on Linux. On Linux, without a running Secret Service, `nc.open` fails with `keyStoreUnavailable`.
- **Windows share the database.** All windows share one open database per name, and each page has a session of its own. A window's close and a quit wait at most one second for the pages to write what their hide hooks hold.
- **No Android or iOS.** The plugin runs on desktop: Linux, macOS and Windows.

## Tests

- `cargo test -p tauri-plugin-nocentraldb` runs the sessions, the origin check and the commands on Tauri's mock runtime.
- `node crates/tauri-plugin-nocentraldb/tests/app/run.mjs` builds and runs `tests/app`, a minimal Tauri app whose page runs the SDK through `core: tauri()` in the platform's WebView.
- CI runs both on Linux, macOS and Windows (`.github/workflows/tauri.yml`).
