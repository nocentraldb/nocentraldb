# RFC 0020: Tauri apps: the core runs natively in the app's Rust process, and the page reaches it through a plugin

REQUEST FOR COMMENTS · NOVEMBER 2026 · Ticket NOC-656

This RFC defines how a desktop app built with [Tauri](https://tauri.app) runs NoCentralDB. The core does not run in the WebView. It runs natively in the app's Rust process, on native SQLite and the platform keystore, as the Rust SDK runs it. A Tauri plugin hosts the bridge the browser SDK already speaks to its worker, and the TypeScript SDK in the page sends the same bytes through Tauri's IPC instead of to a worker. One build covers Linux, macOS and Windows.

It carries out the owner's decision on NOC-652 and builds on the SDK API of [RFC 0009](0009-sdk-api.md) and the local view of [RFC 0006](0006-local-view.md); [How this RFC relates to the others](#how-this-rfc-relates-to-the-others) names the rest.

**How to give feedback.** Start a discussion in the category [RFC feedback](https://github.com/nocentraldb/nocentraldb/discussions/categories/rfc-feedback), naming RFC 0020 and the section you mean, or open a pull request against this file to change its text. [Giving feedback](README.md#giving-feedback) says how, and what happens to your point.

**Status.** Decided, 2026-11-29. The owner decided its open choices as this text states them ([Decisions](#decisions)), after deciding that a Tauri app runs the core natively, with a thin bridge to the page and no fallback store in the WebView ([decision](../../factory/decisions/2026-11-29-NOC-652-a-tauri-app-runs-the-rust-core-natively-in-its-rust-process-with-a-thin-bridge-to-the-page-and-no-indexeddb-store-is-added.md)). NOC-672 builds it.

**At 0.1.** Not built. Release 0.1 runs in a Tauri app only in the WebView, as in a browser: on macOS and Windows, and not on Linux, whose WebKitGTK has no OPFS sync access handle yet.

**Out of scope.** Tauri on Android and iOS, which have neither the keystores the Rust SDK reaches nor the plugin's tests; they follow in their own RFC. Electron and other WebView hosts, which could host the same bridge in the same way. A database in the WebView of a Tauri app, which keeps working where the WebView has OPFS and is not this RFC's subject. The app's own Rust code reading the same database, which [Options not taken](#options-not-taken) names as a later step.

## Summary

| Question | Answer |
| --- | --- |
| What ships? | A Rust crate, `tauri-plugin-nocentraldb`, in `crates/tauri-plugin-nocentraldb`, and a subpath of the TypeScript SDK, `@nocentraldb/sdk/tauri`, in `packages/sdk`. |
| How does an app open a database? | The app adds the plugin in its Rust `main`. The page calls `nc.open` as in a browser, with `core: tauri()`. |
| What does the app configure? | In Rust, the directory that holds the databases, by default the app's data directory, and, for its tests and CI, key files instead of the keystore. In the page, what `nc.open` takes in a browser: model, lock, relay, name, pairing, recover, admission, warnings. |
| Where does the data live? | In SQLite files in `<app data>/nocentraldb/<name>/`, natively. The WebView keeps only the page outbox's unwritten rich-text edits, until the next open writes them. |
| Where do the keys live? | In the platform keystore, as with the Rust SDK: the Keychain on macOS, the Credential Manager on Windows, the Secret Service on Linux. In key files only when the app's Rust side asks for them, for its tests and CI. |
| How many databases, how many windows? | One open database per name in the app's process, shared by every window. Each page that opens it has a session of its own. |
| What from the browser no longer applies? | Every rule about tabs, workers and OPFS: the lock per transaction, the syncing tab, `waitingForTab`, the worker's restart after a hidden page, `storageLost`, persistent storage. |
| How do events reach the page? | Through one Tauri channel per session, which carries the answers and the events in the order the core sends them. |
| Rich text? | The binding speaks the same calls. A window's close waits until its bindings have written; on a reload or a navigation, the page outbox of NOC-655 keeps what they had not written yet. |
| Who may call the plugin? | Only the windows the app grants the plugin's permission, and only pages of the app's own origin. |
| How is it tested? | Rust tests on Tauri's mock runtime, and a test app built and run on Linux, macOS and Windows in CI, with each platform's keystore. |

## The problem

The browser SDK keeps a database on OPFS, through a sync access handle in a dedicated worker ([RFC 0006, "The browser"](0006-local-view.md#the-browser)). A Tauri app shows its pages in the platform's WebView: WebKitGTK on Linux, WKWebView on macOS and WebView2 on Windows. WebKitGTK 2.52 does not implement the sync access handle; no setting turns it on, and the upstream fix is in no release yet ([Appendix: the spike](#appendix-the-spike)). So a Tauri app cannot open a database on Linux today.

A Tauri app has more than a WebView, though. Its Rust process runs for as long as the app runs, reaches the file system and the platform keystore, and can run the Rust SDK as it is. The browser SDK already talks to its core through one narrow channel: CBOR requests in, CBOR answers and events out (`nocentraldb::bridge`). That channel can cross Tauri's IPC as well as a worker's `postMessage`.

## Terms

- **Plugin.** A Tauri plugin: a Rust crate the app adds to its `tauri::Builder`, whose commands the page calls with `invoke`. This RFC's plugin is `tauri-plugin-nocentraldb`.
- **Page.** A web page loaded in one of the app's WebViews. A reload or a navigation starts a new page in the same WebView.
- **Window.** One of the app's windows with its WebView, named by its label in Tauri.
- **Session.** What the core keeps for one `nc.open` of one page: its channel, its cursors, its rich-text leases, the spaces whose status it follows, and its answers to the relay and admission asks. A database can have several sessions; a session has one database.
- **Tauri core.** The `Core` that `tauri()` gives `nc.open`: the page's side of the plugin.

The other terms are the [glossary's](../glossary.md).

## The packages

**The Rust crate** is `tauri-plugin-nocentraldb`, in `crates/tauri-plugin-nocentraldb`, published to crates.io with the other Rust crates and under the same version. Its name follows Tauri's convention for plugin crates, `tauri-plugin-<name>`, which Tauri's tooling and its users look for. It depends on `nocentraldb` with the feature `bridge`, and on `tauri` 2. The bridge stays a hidden module of `nocentraldb`: the crate's only public names are those of [On the Rust side](#on-the-rust-side), and the message protocol between the plugin and the page stays internal to the two packages.

**The TypeScript side** is a subpath export of the package the page already uses, `@nocentraldb/sdk/tauri`, in `packages/sdk/src/tauri/`. It exports one function, `tauri()`, which gives a `NativeCore`: an opaque value that `nc.open` takes as `core`, and that the app passes on as it is. It lives in the SDK because it plugs into what the SDK keeps internal, its `Core` and `connect`, so no new internal name becomes public. The subpath keeps Tauri's code out of a browser bundle: an app that never imports it ships none of it. The subpath uses `@tauri-apps/api` for `invoke` and `Channel`, as an optional, exactly pinned entry in `peerDependencies`, as the SDK takes `yjs` (2026-11-27, NOC-564).

**Both halves come from one release.** The crate reaches the app through Cargo and the subpath through npm, so an app can update one and not the other. The bridge's protocol is not versioned, since the browser SDK ships both of its halves in one build. So the page's `open` sends the SDK's version, and the plugin refuses a page whose version differs from its own with `invalidValue`, and a text that names both versions and says to update both together. A versioned protocol that tolerates a difference was not taken: every later change of a call would need a rule for old pages, and the two packages are released together anyway.

**Tauri's version.** The crate pins `tauri` exactly, as every Rust dependency of the repository is pinned, so an app uses the Tauri release the plugin was built with, and the plugin follows Tauri's releases. A range such as `tauri = "2"` would let an app choose its Tauri release freely, but it would be the one unpinned dependency of the repository. Tauri 3 is in alpha; the plugin moves to it once it is stable.

## Opening a database

### On the Rust side

The app adds the plugin in its Rust `main`:

```rust
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_nocentraldb::init())
        .run(tauri::generate_context!())
        .expect("the app runs");
}
```

`init()` keeps the databases in `<app data>/nocentraldb/`, where `<app data>` is Tauri's `app_data_dir()`: the directory of the app's identifier under the user's data directory, such as `~/.local/share/<identifier>` on Linux, `~/Library/Application Support/<identifier>` on macOS and `%APPDATA%\<identifier>` on Windows. An app that keeps its data elsewhere uses the builder:

```rust
tauri_plugin_nocentraldb::Builder::new()
    .dir("/srv/my-app/data")   // the directory that holds the databases
    .build()
```

RFC 0009 left the platform's app data directory as a default that "can come later on top" of `path` ([RFC 0009, "The Rust SDK"](0009-sdk-api.md#the-rust-sdk)); the plugin is that layer, since Tauri knows the app's identifier.

The keys stay in the platform keystore, since a desktop app has one. The builder's one other setting is for an app's tests and CI: `.key_files(dir)` keeps each database's keys in `<dir>/<name>.keys` instead, so a CI run on macOS leaves no keychain entry behind, and `nc.deleteDatabase` deletes the file with its database. Only the file's permissions protect those keys, so an app ships without it. The setting is the Rust side's alone: a key file the page could name would put the key where RFC 0003 keeps it from ([RFC 0003, "The member key"](0003-keys-and-cryptography.md#the-member-key)). That is everything the Rust side configures.

### In the page

```ts
import { nc } from "@nocentraldb/sdk";
import { tauri } from "@nocentraldb/sdk/tauri";
import { model } from "./model";
import lock from "./model.lock.json";

const db = await nc.open({
  model,
  lock,
  relay: "wss://relay.example.com",
  name: "default",
  core: tauri(),   // the core in the app's Rust process
});
```

`nc.open` with `core: tauri()` does what [RFC 0009, "Open and close"](0009-sdk-api.md#open-and-close) lists, in that order, with the core in the app's process instead of a worker. It checks the model against the lock in the page, before it calls the plugin, as in a browser. It takes the options a browser takes, with the same meaning: `model`, `lock`, `relay` (a URL or a function), `name`, `pairing`, `recover`, `admission` and `warnings`. `name` follows the browser's rule, 1 to 64 characters of `a`–`z`, `0`–`9`, `-` and `_`, `"default"` when left out, and names the directory `<dir>/<name>/`, which holds the database as the Rust SDK's `path` does. The browser's storage options, `persistentStorage` and `ifStorageLost`, have no effect: native storage is never evicted, and `db.durability` reports it as persistent.

One `nc.open` that works in both a browser and a Tauri app is one line:

```ts
const db = await nc.open({ model, lock, relay, ...(isTauri() ? { core: tauri() } : {}) });
```

`isTauri()` is `@tauri-apps/api/core`'s. The SDK does not choose the Tauri core on its own when it finds Tauri: an app that runs the same page in a browser and in Tauri says where its data lives, as RFC 0009 asks of every open.

### What the page may not choose

The page never names a path, a key file, `inMemory` or `agent`. The plugin takes `name` and builds the path from its own directory, so no page can open a directory outside it; the name's rule keeps out `..` and separators. The member is a device: an agent runs the Rust SDK or the MCP server ([RFC 0017](0017-mcp-server.md)), not a Tauri page. A test that wants a database in memory opens it in a browser or in Node.js.

## State in the core

### One database per name, shared by the windows

The plugin keeps at most one open `Db` per name for the whole app. The first session that opens a name opens the database with its options. A later session, from the same window or another, joins the open database:

- a session whose lock differs from the open database's is refused with `modelRefused`;
- a session whose relay differs, a URL against another URL, a function or no relay, is refused with `invalidValue`, and its message names the database and says that every page that opens it names the same relay, so two relays never take turns on one database;
- a session that gives an admission function where the open database has none, or none where it has one, is refused with `invalidValue` the same way, so no page's function goes uncalled in silence;
- a session with a relay function gets the relay asks while it is the first session that gave one; when it ends, the next such session gets them.

Every session reads and writes the same database, and each sees the others' writes through its fold events at once. The database closes when its last session ends: its relay connection ends, its subscriptions end, and every write that resolved is committed, as `db.close()` promises ([RFC 0009, "Open and close"](0009-sdk-api.md#open-and-close)). The next `nc.open` opens it again; native SQLite opens in milliseconds.

### A session per page

A session ends when its page calls `db.close()`, when the page reloads or navigates away (Tauri's page-load event), and when its window is destroyed. The plugin then does what `db.close()` does for that session alone: it gives back the session's rich-text leases with the clocks they reached, drops its cursors, stops following its spaces' status, and declines its open relay and admission asks. A call that the session already sent is answered first, so a write that left the page is committed even when the page is gone ([Rich text](#rich-text)).

The page's session is not the database: hiding a window, minimising it or switching to another app ends nothing. The core keeps syncing while every window is hidden, for as long as the app runs.

Inside the core, `nocentraldb::bridge` today owns one database. Its state splits in two: what belongs to the database, kept once per name, and what belongs to a session, kept once per session. The split is internal to the crate and changes no protocol message.

### What no longer applies from the browser

With the core in the app's process, nothing of the browser's storage rules applies:

- **No tabs, no worker, no OPFS.** There is no lock per transaction, no syncing tab, no `BroadcastChannel`, and no Web Lock ([RFC 0012](0012-multi-tab-browser-storage.md)). `waitingForTab` never appears in `db.durability`.
- **No handover after a hidden page.** The browser SDK gives a hidden page's database up and, when the page shows again, opens it again in the worker it kept, with a new core ([RFC 0006, "The browser"](0006-local-view.md#the-browser); NOC-698); in Tauri, a session outlives its page being hidden, and the rich-text binding never has to open its lease again under a new core.
- **No `storageLost` and no `storageUnavailable` for a missing OPFS.** The database and its keys are not in the WebView, so the WebView's storage cannot lose them; only the page outbox's unwritten rich-text edits wait there ([Rich text](#rich-text)). A database whose keystore entry is gone fails with `storageFailed`, as the Rust SDK's does.
- **No out-of-memory trap of a wasm core.** A panic in the native core while it answers a call fails that call with `storageFailed`, and every later call of that session fails the same way, with a text that tells the app to open the database again, as a trapped wasm core does today.

## Keys, pairing and recovery

The core runs the Rust SDK, so keys, pairing and recovery work as [RFC 0009, "The Rust SDK"](0009-sdk-api.md#the-rust-sdk) says, and the page reaches them through the calls the browser SDK already makes. No key reaches the page, the WebView's storage or the IPC.

| Platform | Keystore | What the app and its user should know |
| --- | --- | --- |
| macOS | The Keychain, through `keyring-core`'s Apple store | The Keychain ties an entry to the app's code signature. A build signed with another identity, such as every unsigned development build, asks the user once to allow access. |
| Windows | The Credential Manager, through `keyring-core`'s Windows store | Every process of the same Windows user can read the entry; the Credential Manager does not separate apps. |
| Linux | The Secret Service over D-Bus, through `keyring-core`'s zbus store | Needs a running Secret Service, such as GNOME Keyring or KWallet. Without one, `nc.open` fails with `keyStoreUnavailable`, whose text in a Tauri app names the missing Secret Service, not a key file. In a Flatpak, the manifest must grant `org.freedesktop.secrets`. |

The entry is the Rust SDK's: the service `nocentraldb`, the canonical path of the database's directory as its user, and RFC 0003's key record as its secret. Moving the app's data directory loses the link, as it does for every Rust SDK database.

**Pairing and recovery** are the Rust SDK's: `nc.open({ pairing: "request" })` opens a database waiting to be paired, `recover` opens one from the recovery code, and `db.account` pairs, shows the recovery code and removes members ([RFC 0009, "Accounts and devices"](0009-sdk-api.md#accounts-and-devices); [RFC 0019](0019-pairing-through-the-relay.md) once it is built). The recovery code waits in the keystore entry until the user confirms it, as natively.

## Calls, events and subscriptions over Tauri's IPC

The plugin has three commands, all on raw bytes, so no request or answer is turned into JSON:

- **`open`** takes the bridge's `open` request, the SDK's version and a Tauri `Channel`. It starts the session, opens or joins the database, and answers the session's handle. From then on, everything the core sends the session goes through that channel.
- **`call`** takes one bridge request and the session's handle, in a request header. It returns at once; the answer comes through the session's channel.
- **`delete_database`** takes the request of `nc.deleteDatabase({ name, core: tauri() })` and deletes that closed database with its keys, as [RFC 0009, "Deleting a database"](0009-sdk-api.md#deleting-a-database) says.

**Answers and events share one channel, in order.** The worker sends its answers and its events through one stream today, and the SDK relies on their order: a `spaceStatus` event follows the answer to the `space.status` that asked for it, and a `folded` event that a write caused never overtakes that write's answer. One channel per session keeps that order exactly. Answering through `invoke`'s own response, with events on a channel beside it, was not taken: Tauri promises no order between the two.

**Calls.** A session's calls are answered one at a time, in the order sent, as the bridge answers them today. Two sessions' calls run side by side on the shared database, as two tasks of one Rust SDK `Db` do.

**Events and subscriptions.** Every event of [the bridge](../../crates/nocentraldb/src/bridge/mod.rs) reaches the session it concerns: `folded` after each fold, `sync`, `spaceStatus` for the spaces the session follows, `spaces`, `durability`, `view`, and the relay and admission asks. Each session has a fold feed of its own on the database. `subscribe`, `db.sync.current()` and `space.status` work in the page as in a browser, since they are built on these events. Tauri's global events, `emit` and `listen`, were not taken: every window could listen to them, and they carry JSON.

## Rich text

The editor binding speaks the calls it speaks to a worker: `richText.open` leases a client id, `richText.pull` and `richText.write` follow, and `richText.close` gives the lease back ([RFC 0013, "An editor: the binding"](0013-rich-text.md#an-editor-the-binding)). A lease belongs to the session, so a reload gives it back with its clock, and the next page leases again.

**An edit typed just before the page goes away.** The binding writes after a 500 ms pause in typing, and on hide ([decision](../../factory/decisions/2026-11-21-NOC-430-the-rich-text-editor-writes-a-change-at-each-pause-in-typing.md)). In a browser, a closed tab can end the worker before that write commits (NOC-651). In Tauri the core outlives the page: once a write's request has left the page, the core commits it, whatever happens to the page. What is left is the request that has not yet left a page that is going away. The plugin closes that gap for the cases it sees coming:

- **A window that closes, or an app that quits.** The plugin holds the close until every session of that window has sent what its bindings hold and had it answered, for at most one second, and then lets the window close. When the app quits, it does the same for every window before the process ends. An app that handles the close itself, such as one that hides its window to the tray, keeps doing so; the plugin waits only when the window really closes.
- **A reload or a navigation.** The binding's hide write goes out on `pagehide`, as in a browser. WebView2 on Windows sends it. WebKit, on macOS and Linux, sends nothing a page asks for on `pagehide`, as the test app measured on all three platforms ([Testing on Linux, macOS and Windows](#testing-on-linux-macos-and-windows)). So the binding also uses the page outbox of NOC-655, as in a browser: on a hide it puts what it has not written yet into `localStorage`, synchronously, and the next open writes it ([RFC 0013, "When the page goes away: the outbox"](0013-rich-text.md#when-the-page-goes-away-the-outbox)).

**What the outbox costs.** It keeps an unwritten edit in `localStorage`, in plaintext and outside the database, where erasure does not reach it, until the next open writes it. The close and quit hold stays, so a window that closes writes through the plugin and leaves nothing in the WebView. What is not covered stays: a crash or a kill of the app's process loses the edit of the last pause, as it loses every write that had not resolved.

## The security boundary

Every page that can call the plugin reads and writes every database of the app, with every space its member belongs to. So the boundary is which pages can call it.

- **Tauri's permissions.** The plugin's commands need its permission, `nocentraldb:default`, which allows `open`, `call` and `delete_database`. The app grants it in a capability file, to the windows it names. A window without the capability cannot reach the plugin. The plugin's README shows a capability that grants it to the app's main window only.
- **Only the app's own pages.** A Tauri capability can also be granted to remote URLs. The plugin refuses `open` from a page that is not of the app's own origin, whatever the capability says. The app's own origin is that of its bundled frontend, and in a development build that of the `devUrl` in its Tauri config. A remote page that can call the plugin reads every space of the app, and a page loaded from the internet can change without a release. There is no option to allow it.
- **Inside the app.** Content crosses the IPC in plaintext, inside the app's own process and its WebView; it reaches no network and no file. A script that runs in a granted page reads what the page reads, as a script in a browser tab does. An app that loads scripts it does not control should use Tauri's isolation pattern. The plugin logs no request, answer or event; a logger the app adds to Tauri's IPC would see content, and the README says so.
- **No space scoping per window.** A window cannot be limited to some spaces. An app that needs that runs the narrow part as an agent with an ad-hoc space ([RFC 0009, "Sub-agents and ad-hoc spaces"](0009-sdk-api.md#sub-agents-and-ad-hoc-spaces)).

## Testing on Linux, macOS and Windows

Three layers, each on all three platforms:

1. **The plugin on Tauri's mock runtime.** Rust tests build the plugin into `tauri::test::mock_builder()` and call its commands as a page would. They need no WebView and cover the sessions, the shared database, the refusals, the version check and a session's end. They run in CI on all three, in the plugin's own job. `pnpm gates` runs them on macOS and Windows, and on a Linux machine that has the WebKitGTK and GTK headers Tauri links; on one without them it skips them and says why, so the gate needs no system package.
2. **A test app.** `crates/tauri-plugin-nocentraldb/tests/app` is a minimal Tauri app whose page runs the SDK's tests through `core: tauri()`: open, write, read, subscribe, two windows on one database, a reload, a window's close with an unwritten rich-text edit, a quit, and pairing between two apps through a local relay. The page reports each result to the app's Rust side, which ends the process with the outcome. This works on every platform; WebDriver does not, since Tauri's driver has no macOS support.
3. **The keystores.** The test app runs against each platform's real keystore: the runner's login keychain on macOS, the Credential Manager on Windows, and GNOME Keyring under `dbus-run-session` on Linux. One test runs Linux without a Secret Service and expects `keyStoreUnavailable`.

The CI workflow runs layers 1 to 3 on `ubuntu-24.04`, `macos-latest` and `windows-latest` for every pull request that touches the plugin, the bridge or the SDK, and on `main`. The repository is public, so these runners cost no money; they add CI time to such a pull request, which the workflow's first runs measure.

## Options not taken

- **A separate npm package**, such as `@nocentraldb/tauri`. It would need the SDK's `Core` and `connect` as public names, and a third version to keep in step.
- **A separate entry point,** `import { nc } from "@nocentraldb/sdk/tauri"`, whose `nc.open` always runs in Tauri. It reads well, but an app that runs the same page in a browser and in Tauri would need two imports and a build switch instead of one option.
- **The SDK choosing Tauri on its own** when it runs in Tauri with the plugin present. It saves one line, but where the data lives would then depend on what the SDK finds, not on what the app said.
- **One core per window.** Each window would open the database itself, with its own sync, and two cores would write one SQLite file and one keystore entry. One database per name shared by every window avoids all of it, which the browser cannot do and the app's process can.
- **The app's Rust code using the same database,** with a Rust `Db` handle from the plugin, for example to sync while no window is open. The design leaves room for it, since the plugin holds the `Db`, but it adds a second way to open with its own options, so it waits until an app needs it.
- **The close and quit hold alone, with no outbox in Tauri.** It would keep every edit in the database and none in the WebView's storage, but on WebKit, on macOS and Linux, an edit typed just before a reload or a navigation would be lost, since nothing the page sends on `pagehide` reaches the plugin.

## What this does not do

- It does not run on Android or iOS.
- It does not separate windows: every granted page reaches every space of the app.
- It does not protect content from code running in the app's process or a granted page, nor the keystore entry from other processes of the same user on Windows, or of the same session on Linux.
- It does not keep the typing of the last 2 s when the app crashes or is killed.
- It does not keep every edit out of the WebView's storage: an edit typed just before a reload or a navigation waits in `localStorage`, in plaintext, until the next open writes it.
- It does not let a page and the app's own Rust code share a database yet.

## Agreement with GENESIS.md

- **The relay never reads content.** Nothing changes between the core and the relay: the core is the Rust SDK.
- **Every copy converges.** The core is the same; only the channel to the page changes.
- **Nothing is lost silently.** A window's close and a quit wait for the bindings' writes, and the page outbox keeps a reload's edit; a crash's limit is named. No on-device format is added beyond the browser's outbox.
- **Say plainly what it does not do.** [What this does not do](#what-this-does-not-do) and the keystore table name the limits.
- **A developer doesn't need to care about keys.** The keystore is the platform's, as with the Rust SDK, and no key reaches the page.
- **The apps only read from a result that is computed.** The page reads the view through the core, as in a browser.
- **One core.** The core is the Rust SDK, natively. The page's API is the browser SDK's, and behaviour does not fork: the rules that differ are the browser's storage rules, which have nothing to do in a native process.

## Changes to the decided RFCs

RFC 0006's "Where the view lives" and RFC 0009's "Open and close" each gain one line that names Tauri apps and links here (follow-up 7). Nothing else in a decided RFC changes: the bridge's split into database and session is internal, and every public name this RFC adds is its own.

## Follow-up tickets

NOC-672 builds 1 to 6, apart from the WebKitGTK note of 6, which is NOC-657's; 7 follows as a documentation change:

1. The bridge's split into database and session state, natively, with `open` taking a path from the plugin (in `nocentraldb`, behind the feature `bridge`).
2. The crate `tauri-plugin-nocentraldb`: `init`, `Builder::dir`, the commands, the permission, the origin check and the version check, with the mock-runtime tests.
3. `@nocentraldb/sdk/tauri`: `tauri()`, the `core` option of `nc.open`, the channel, and the refusal of a different version.
4. A window's close and a quit that wait for the rich-text bindings, and the measurement of a reload's `pagehide` write on each platform.
5. The test app and the CI workflow on Linux, macOS and Windows, with the keystores.
6. The docs: a Tauri guide, the plugin's README with its capability, and which WebKitGTK release opens a database in the WebView itself (NOC-657).
7. The cross-links in RFC 0006 and RFC 0009.

## How this RFC is tested

The RFC has no test of its own beyond the repository's RFC checks. Its rules are tested by the layers of [Testing on Linux, macOS and Windows](#testing-on-linux-macos-and-windows), as the build tickets build them.

## Appendix: the spike

**WebKitGTK (NOC-652).** In `libwebkitgtk-6.0` 2.52.6, the same source as the `libwebkit2gtk-4.1` Tauri uses, `createSyncAccessHandle()` answers `NotSupportedError`, and every later attempt on the file `InvalidStateError`, because the network process keeps the file's lock on that path. Outside Apple's platforms, `IPC::SharedFileHandle::create` returns nothing, so no setting reaches it. WebKit fixed it upstream on 2026-08-01 (bug 231818); the tags `webkitgtk-2.54.0` to `2.54.3` do not have the fix. WKWebView on macOS has Apple's implementation, and WebView2 on Windows is Chromium.

**A plugin hosts the bridge (NOC-656).** A throwaway plugin of 40 lines built against `tauri` 2.13.0 on Linux, with WebKitGTK 2.52.6. It keeps one `Bridge` in Tauri's managed state behind an async mutex, answers a raw `invoke` body with `Bridge::handle`'s bytes as a raw `tauri::ipc::Response`, and forwards the database's events through a `tauri::ipc::Channel` of raw bytes. It compiles: `Bridge`, its `Events` and the future of `Bridge::handle` are all `Send`, which an async Tauri command needs. It was not run in an app. Two things the build must add came out of it: the bridge's `open` takes no path natively today, only `inMemory`; and the bridge owns one database, where the plugin needs one database shared by several sessions.

**Still to measure.** Whether Tauri's IPC carries raw bytes without turning them into JSON on every platform, and at what cost for a large answer, such as a page of 1,000 objects; and whether an IPC request sent from `pagehide` leaves the page on each WebView. The test app measures both.

## How this RFC relates to the others

It runs the SDK API of [RFC 0009](0009-sdk-api.md) through the bridge of the browser SDK, with the native storage of [RFC 0006, "Where the view lives"](0006-local-view.md#where-the-view-lives) instead of the browser's, and replaces, inside a Tauri app, the tab rules of [RFC 0012](0012-multi-tab-browser-storage.md). It keeps keys as [RFC 0003](0003-keys-and-cryptography.md) and accounts as [RFC 0010](0010-accounts.md) say, runs the rich-text binding of [RFC 0013](0013-rich-text.md) unchanged, and changes nothing in the relay protocol of [RFC 0007](0007-relay.md).

## Decisions

- **2026-11-29 · A Tauri app gets the crate `tauri-plugin-nocentraldb` and the subpath `@nocentraldb/sdk/tauri`, which exports `tauri()`.** ([decision](../../factory/decisions/2026-11-29-NOC-669-a-tauri-app-gets-the-crate-tauri-plugin-nocentraldb-and-the-subpath-nocentraldb-sdk-tauri.md))
- **2026-11-29 · A page opens the Tauri core with `nc.open({ core: tauri() })`, and the SDK never picks it on its own.** ([decision](../../factory/decisions/2026-11-29-NOC-669-a-page-opens-the-tauri-core-with-the-core-option-of-nc-open-and-the-sdk-never-picks-it-on-its-own.md))
- **2026-11-29 · The plugin keeps databases in `<app data>/nocentraldb/<name>`, `Builder::dir` changes the directory, and the page names only a name.** Superseded on 2026-12-06 with `Builder::key_files` (below). ([decision](../../factory/decisions/2026-11-29-NOC-669-the-tauri-plugin-keeps-databases-in-the-app-data-directory-and-the-page-names-only-a-name.md))
- **2026-11-29 · The plugin refuses a page of another SDK version with `invalidValue`, and the text names both versions.** ([decision](../../factory/decisions/2026-11-29-NOC-669-the-tauri-plugin-refuses-a-page-of-another-sdk-version-with-invalidvalue-naming-both-versions.md))
- **2026-11-29 · The plugin pins `tauri` exactly, and follows Tauri's releases.** ([decision](../../factory/decisions/2026-11-29-NOC-669-the-tauri-plugin-pins-tauri-exactly.md))
- **2026-11-29 · A window's close and a quit wait at most 1 s for the rich-text writes, and Tauri uses no `localStorage` outbox.** Superseded the same day: Tauri uses the outbox too, and the close and quit hold stays (below). ([decision](../../factory/decisions/2026-11-29-NOC-669-a-tauri-app-holds-a-window-s-close-and-a-quit-for-at-most-1-s-until-the-rich-text-writes-are-answered.md))
- **2026-11-29 · The plugin needs the permission `nocentraldb:default` and accepts only pages of the app's own origin.** Superseded on 2026-12-06 with `delete_database` (below). ([decision](../../factory/decisions/2026-11-29-NOC-669-the-tauri-plugin-needs-the-permission-nocentraldb-default-and-accepts-only-pages-of-the-app-s-own-origin.md))
- **2026-11-29 · One database per name, shared by every window with a session per page, closed with its last session.** ([decision](../../factory/decisions/2026-11-29-NOC-669-a-tauri-app-keeps-one-database-per-name-shared-by-every-window-with-a-session-per-page.md))
- **2026-11-29 · The plugin, as well as `nocentraldb-wasm`, turns on the hidden feature `bridge`, and the crates release in lockstep.** ([decision](../../factory/decisions/2026-11-29-NOC-669-the-tauri-plugin-also-turns-on-the-hidden-bridge-feature-and-the-crates-release-in-lockstep.md))
- **2026-11-29 · A page that names another relay than the open database is refused with `invalidValue`.** ([decision](../../factory/decisions/2026-11-29-NOC-673-a-tauri-page-that-names-another-relay-than-the-open-database-is-refused-with-invalidvalue.md))
- **2026-11-29 · A page whose admission function differs from the open database's is refused with `invalidValue`.** ([decision](../../factory/decisions/2026-11-29-NOC-673-a-tauri-page-whose-admission-function-differs-from-the-open-databases-is-refused-with-invalidvalue.md))
- **2026-11-29 · `tauri()` returns a `NativeCore`, the opaque type `nc.open` takes as `core`.** ([decision](../../factory/decisions/2026-11-29-NOC-673-tauri-returns-a-nativecore-which-nc-open-takes-as-core.md))
- **2026-11-29 · The gate skips the plugin on Linux without the WebKitGTK headers, and the plugin's own CI job runs it on three platforms.** ([decision](../../factory/decisions/2026-11-29-NOC-674-the-gate-skips-the-tauri-plugin-on-linux-without-the-webkitgtk-headers-and-its-own-ci-job-runs-it-on-three-platforms.md))
- **2026-11-29 · In a Tauri app the rich-text binding uses the page outbox of NOC-655 on a reload or a navigation, and a window's close and a quit still wait at most 1 s.** ([decision](../../factory/decisions/2026-11-29-NOC-674-a-tauri-app-keeps-a-reload-s-rich-text-edit-in-the-page-outbox-and-still-holds-a-close-for-at-most-1-s.md))
- **2026-12-01 · `Builder::key_files(dir)` keeps the databases' keys in files instead of the keystore, for an app's tests and CI.** ([decision](../../factory/decisions/2026-12-01-NOC-531-the-tauri-plugin-keeps-keys-in-files-with-builder-key-files.md))
- **2026-12-06 · The plugin keeps databases in `<app data>/nocentraldb/<name>`, `Builder::dir` changes the directory, `Builder::key_files` keeps the keys in files for tests and CI, and the page names only a name.** ([decision](../../factory/decisions/2026-12-06-NOC-669-the-tauri-plugin-keeps-databases-in-the-app-data-directory-and-keys-in-the-keystore-or-for-tests-in-key-files.md))
- **2026-12-06 · The permission `nocentraldb:default` allows `open`, `call` and `delete_database`, and the plugin accepts only pages of the app's own origin.** ([decision](../../factory/decisions/2026-12-06-NOC-669-the-tauri-plugin-needs-the-permission-nocentraldb-default-for-open-call-and-delete-database-and-accepts-only-the-app-s-own-origin.md))

## History

This RFC's History is generated from the [decision log](../../factory/decisions/): `pnpm decisions --rfc 0020` lists each decision whose topics name `rfc-0020`, with its date and its file.
