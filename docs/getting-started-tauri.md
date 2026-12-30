# Getting started in a Tauri app

This guide shows how to build a desktop app with [Tauri](https://tauri.app) and NoCentralDB, from an empty Tauri app to a first write that syncs through a relay. It works the same way on Linux, macOS and Windows.

In a Tauri app the database does not live in the WebView. The core runs natively in the app's Rust process, on native SQLite and the platform keystore, as the Rust SDK runs it. The page uses the TypeScript SDK as in a browser, and the plugin `tauri-plugin-nocentraldb` carries its calls to the core. [RFC 0020](rfc/0020-tauri.md) describes the design. [Getting started in the browser](getting-started-browser.md) covers everything the page does beyond opening the database: queries, members, pairing and erasure work the same way in a Tauri app.

NoCentralDB 0.5 is a pre-release: names and formats can still change before 1.0.

## What you need

- Rust, as `rust-toolchain.toml` pins it, and Node.js 24 or later with pnpm.
- What Tauri needs on each platform ([Tauri's prerequisites](https://tauri.app/start/prerequisites/)):
  - On Linux, WebKitGTK 4.1 and GTK 3. On Debian and Ubuntu, that is `libwebkit2gtk-4.1-dev`.
  - On macOS, the Xcode command line tools.
  - On Windows, WebView2, which Windows 10 and 11 ship.
- A keystore for the member's keys:
  - On macOS, the Keychain.
  - On Windows, the Credential Manager.
  - On Linux, a running Secret Service, such as GNOME Keyring or KWallet. A desktop session usually has one. A bare window manager or a container may not.
- Tauri 2.13.0. The plugin pins `tauri` exactly, so your app uses this release too.
- Two packages of the same NoCentralDB release:
  - The crate `tauri-plugin-nocentraldb`, from crates.io.
  - The npm package `@nocentraldb/sdk`, whose subpath `@nocentraldb/sdk/tauri` the page imports, from npm:

    ```sh
    npm install @nocentraldb/sdk@beta
    ```

## 1. Make a Tauri app

Start from Tauri's own template, with a TypeScript frontend and any bundler or framework:

```sh
pnpm create tauri-app my-tasks
cd my-tasks
```

The app has two halves: the Rust side in `src-tauri/`, and the page in `src/`.

## 2. Add the plugin on the Rust side

In `src-tauri/Cargo.toml`, pin `tauri` to the plugin's release and add the plugin:

```toml
[dependencies]
tauri = { version = "=2.13.0" }
tauri-plugin-nocentraldb = "=0.5.0-beta.2"
```

Take the plugin at the version of `@nocentraldb/sdk` your page uses: the plugin refuses a page of another SDK release.

Add the plugin in the app's `main`, in `src-tauri/src/main.rs` or the `run` function of `src-tauri/src/lib.rs`:

```rust
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_nocentraldb::init())
        .run(tauri::generate_context!())
        .expect("the app runs");
}
```

`init()` keeps the databases in `<app data>/nocentraldb/<name>/`. `<app data>` is the directory of the app's identifier under the user's data directory:

| Platform | Data directory |
| --- | --- |
| Linux | `~/.local/share/<identifier>` |
| macOS | `~/Library/Application Support/<identifier>` |
| Windows | `%APPDATA%\<identifier>` |

To keep the databases somewhere else, use the builder:

```rust
tauri::Builder::default()
    .plugin(
        tauri_plugin_nocentraldb::Builder::new()
            .dir("/srv/my-app/data")
            .build(),
    )
```

The keys stay in the platform keystore. For your app's tests and CI, `.key_files(dir)` keeps each database's keys in `<dir>/<name>.keys` instead, so a CI run on macOS leaves no keychain entry behind. Only the file's permissions protect those keys, so ship your app without it. That is all the Rust side configures.

## 3. Grant the plugin to your window

A page reaches the plugin only when its window holds the plugin's permission, `nocentraldb:default`. Add it to the capability of your main window, in `src-tauri/capabilities/default.json`:

```json
{
  "identifier": "default",
  "windows": ["main"],
  "permissions": ["core:default", "nocentraldb:default"]
}
```

Every page that holds the permission can read and write every database of the app, with every space its member belongs to. So grant it only to the windows that need it. The plugin answers only the app's own pages, whatever a capability grants:
- in a release build, the bundled frontend;
- in a development build, the `devUrl` of your Tauri config.

A remote page is always refused.

## 4. Write the model and build its lock

Install the SDK and Tauri's JavaScript API in the app, at the versions they pin:

```sh
pnpm add @nocentraldb/sdk @tauri-apps/api@2.13.0
```

The schema is written once, in TypeScript, in `src/model.ts`:

```ts
import { nc } from "@nocentraldb/sdk";

export const model = nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
    },
    {
      indexes: {
        byStatus: nc.index({ where: ["status"], orderBy: ["title"] }),
      },
    },
  ),
});
```

Build its lock next to it, and commit `model.lock.json` with your code:

```sh
cd src && npx ncdb model build && cd ..
```

[Getting started in the browser, step 2](getting-started-browser.md#2-write-the-model-and-build-its-lock) says more about the model and the lock.

## 5. Open the database in the page

The page opens the database with `nc.open`, as in a browser. The difference is one option: `core: tauri()` runs the core in the app's Rust process.

```ts
import { nc } from "@nocentraldb/sdk";
import { tauri } from "@nocentraldb/sdk/tauri";
import { model } from "./model";
import lock from "./model.lock.json";

const db = await nc.open({ model, lock, name: "tasks", core: tauri() });
```

`nc.open` checks the model against the lock in the page first. Then it opens `<app data>/nocentraldb/tasks/`. A name is 1 to 64 characters of `a`–`z`, `0`–`9`, `-` and `_`, and `"default"` when you leave it out. The page never names a path.

The browser's storage options, `persistentStorage` and `ifStorageLost`, have no effect here. Native storage is never evicted, and `db.durability` reports the copy as persistent.

A page that runs both in a browser and in Tauri chooses the core in one line:

```ts
import { isTauri } from "@tauri-apps/api/core";

const db = await nc.open({
  model,
  lock,
  ...(isTauri() ? { core: tauri() } : {}),
});
```

The SDK never chooses the Tauri core on its own: where the data lives stays a choice your app states.

## 6. Write and read

From here on, the page uses the same calls as in a browser:

```ts
const space = await db.spaces.create();
const written = await space.write((tx) => {
  tx.create(model.tasks, { title: "Write the README", status: "open" });
});

const page = await db.find(model.tasks.indexes.byStatus.where("open"));
console.log(page.items.map((task) => task.title));

const stop = db.subscribe(model.tasks.indexes.byStatus.where("open"), (page) => {
  console.log(`${page.items.length} open tasks`);
});
```

A write resolves when it is committed to SQLite in the app's process.

## 7. Sync through a relay

Open the database with the relay's URL, and the core syncs in the background:

```ts
const db = await nc.open({
  model,
  lock,
  name: "tasks",
  relay: "wss://relay.example.com",
  core: tauri(),
});

const space = await db.spaces.create();
const written = await space.create(model.tasks, { title: "Synced", status: "open" });
await db.sync.confirmed(written.change);
console.log("the relay holds the change");
```

For development, run the local relay from a clone of this repository, with your app's invitation. The page reads it with `await db.invitation()`:

```sh
cargo run -q -p ncdb-relay-server --bin ncdb-relay -- \
  --database relay.sqlite --listen 127.0.0.1:7700 \
  --allow-invitation "ncdb-invite-1:…"
```

Then open with `relay: "ws://localhost:7700"`. [Getting started in the browser, step 9](getting-started-browser.md#9-sync-through-a-relay) explains what the relay sees and how a second member joins.

The core keeps syncing while a window is hidden or minimised, for as long as the app runs.

## Windows, pages and sessions

The plugin keeps at most one open database per name for the whole app, and every window shares it:

- A second window that opens the same name joins the open database and sees the other windows' writes at once.
- A page that opens it with another `model.lock.json` is refused with `modelRefused`.
- A page that names another relay, or another kind of relay function, is refused with `invalidValue`, and so is one that differs in whether it gives an `admission` function. So two relays never take turns on one database.

Each page that opens the database has a session of its own, and the session ends when:
- the page calls `db.close()`;
- the page reloads or navigates away;
- its window is destroyed.

The database closes when its last session ends, and opens again in milliseconds on the next `nc.open`.

Two windows, or two pages, that open the same name share the database at once, so both can see it empty before either writes. Seed it once, as [Fill a new database once](getting-started-browser.md#fill-a-new-database-once) shows: check again inside a lock of your app's own, and seed only where `db.account.origin` is `"created"`. A Web Lock serialises the opens of one page; across windows, seed from one window only.

What from the browser does not apply in a Tauri app:
- There are no tabs and no worker, so `waitingForTab` never appears.
- `storageLost` never occurs.
- A database whose keystore entry is gone fails with `storageFailed`.

## Keys on each platform

The keys live in the platform keystore, as with the Rust SDK, and never reach the page, the WebView's storage or the IPC.

| Platform | Keystore | What to know |
| --- | --- | --- |
| macOS | The Keychain | The Keychain admits a later build signed by the same team with the app's identifier. Any other build, such as each unsigned or ad-hoc development build, is kept out: macOS asks the user for the keychain password where it can, and otherwise, or when the person denies or cancels the prompt, `nc.open` fails with `keyStoreAccessDenied`, whose text says to allow the build in Keychain Access or to pair the device again. `Builder::new().key_files(dir)` avoids both while you develop. |
| Windows | The Credential Manager | Every process of the same Windows user can read the entry. |
| Linux | The Secret Service | Without a running Secret Service, `nc.open` fails with `keyStoreUnavailable`, and the error's text names the missing Secret Service. In a Flatpak, the manifest must grant `org.freedesktop.secrets`. |

Moving the data directory loses the link to the keystore entry, as it does for every Rust SDK database.

## Security

- **Content stays in the app.** It crosses Tauri's IPC in plaintext, but only inside the app's own process and its WebView. It reaches no network and no file. The plugin logs no request, answer or event.
- **A logger on the IPC sees content.** If you add one to Tauri's IPC, it sees everything the page reads and writes.
- **Scripts in a granted page read what the page reads.** An app that loads scripts it does not control should use Tauri's [isolation pattern](https://tauri.app/concept/inter-process-communication/isolation/).
- **Windows are not separated.** You cannot limit a window to some spaces. Run the narrow part as an agent with an ad-hoc space instead ([RFC 0009, "Sub-agents and ad-hoc spaces"](rfc/0009-sdk-api.md#sub-agents-and-ad-hoc-spaces)).

## Both halves come from one release

The crate comes through Cargo and the subpath through npm, so the two can drift apart. Update them together. A page whose `@nocentraldb/sdk` is of another release than the plugin is refused with `invalidValue`. The error's text names both versions.

## What a Tauri app does not do yet

- **No Android or iOS.** The plugin runs on desktop: Linux, macOS and Windows.
- **A rich-text edit typed right before a reload waits in plaintext.** When a window closes or the app quits, the plugin holds the close for at most one second, so that the rich-text binding writes what it holds. On a reload or a navigation, the binding instead puts what it has not written yet into the WebView's `localStorage`, and the next open writes it, on every platform. Until then the edit sits there in plaintext, where erasure does not reach it.
- **A write the page starts on `pagehide` can be lost.** On macOS and Linux, WebKit does not send a request the page makes on `pagehide`, so such a write never reaches the core. On Windows, WebView2 sends it. Write before the page goes away, or use the rich-text binding, whose outbox covers this.
- **A crash loses the last pause in typing.** If the app crashes or is killed, an edit typed in the last 500 ms is lost, as is every write that had not resolved.
- **The app's own Rust code cannot use the database yet.** Only pages reach it.

## Where to go next

- [Getting started in the browser](getting-started-browser.md), for everything the page can do.
- [RFC 0020](rfc/0020-tauri.md), for the design and its reasons.
- [crates/tauri-plugin-nocentraldb](../crates/tauri-plugin-nocentraldb/README.md), the plugin's README, and its test app in `tests/app/`, a minimal Tauri app whose page runs these calls.
