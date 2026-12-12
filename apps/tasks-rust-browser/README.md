# tasks-rust-browser: the Rust SDK from an app's own crate, in a browser

This example shows an app's own Rust crate running NoCentralDB's Rust SDK, `nocentraldb`, in a browser (NOC-879, NOC-891). An app crate opens its database on OPFS with `OpenOptions::browser`, one tab at a time. For a web app written in TypeScript, or one that runs in several tabs, the SDK is the TypeScript SDK, `@nocentraldb/sdk`.

The crate depends on `nocentraldb` as an app outside this repository would, with no feature, and builds for `wasm32-unknown-unknown` with wasm-bindgen. It runs the task list of [`apps/tasks-rust`](../tasks-rust/README.md), with that app's schema and `model.lock.json`, in a dedicated worker. One browser context opens a database, writes tasks, reads them back through the declared index `byStatus` and syncs with a local relay. A second context pairs with the first through the relay's pairing mailbox and sees the first context's changes.

## Where the database lives

The worker opens the database on OPFS with `OpenOptions::browser("tasks")`, its keys in IndexedDB, so a reload opens the same database and the same device (RFC 0009, "The Rust SDK"; NOC-891). Natively, for the crate's tests, it opens in memory.

## What it cannot do

It runs in one tab at a time. The Rust SDK has no tab handover: the worker that opens a database holds the SDK's storage on OPFS, which every browser database of the origin shares, and gives it back when its last database is dropped, as the worker's `close` does. Meanwhile a second tab's open fails with `StorageFailed`. A worker cannot ask the browser for persistent storage, and the page does not ask, so the browser may evict the database under storage pressure.

## What you need

- Rust, as `rust-toolchain.toml` pins it, with the target `wasm32-unknown-unknown`.
- A C compiler that builds for wasm32, such as clang: the SDK's SQLite for the browser compiles SQLite's C sources.
- wasm-bindgen's command line tool at exactly the version of the `wasm-bindgen` crate the SDK pins, `0.2.130`. `moon run repo:wasm-runner` installs it into `target/tools/bin`.
- Node.js and pnpm, as for the rest of the repository, for the build script, the server and the test.

## Build and run

```sh
pnpm install
moon run repo:wasm-runner
node apps/tasks-rust-browser/build.mjs
node apps/tasks-rust-browser/server.mjs
```

`build.mjs` runs `cargo build --release --target wasm32-unknown-unknown -p tasks-rust-browser`, then `wasm-bindgen --target web` into `target/tasks-rust-browser/pkg`, copies the page and its worker from `web/`, and builds the local relay, `ncdb-relay` on SQLite. `server.mjs` serves the page at `http://127.0.0.1:8337`.

Start a relay that lets the first context's account create spaces. The account is drawn when the page opens, so open the page, then, in its console:

```js
await tasks("open", "ws://127.0.0.1:7700", false);
await tasks("invitation");
```

and start the relay with that invitation:

```sh
./target/tasks-rust-browser/ncdb-relay --database /tmp/relay.sqlite \
  --allow-invitation "ncdb-invite-1:…"
```

The SDK in a browser tries the relay again at least every 5 seconds. `tasks("createSpace")`, `tasks("addTask", space, title)`, `tasks("openTitles")` and `tasks("untilSynced")` then work on that database; `e2e/browser.e2e.mjs` shows the pairing.

## How an app crate is put together

- `Cargo.toml`: `crate-type = ["cdylib", "rlib"]`, `nocentraldb` with no feature, and on wasm32 `wasm-bindgen`, `wasm-bindgen-futures` and `js-sys` at the versions the SDK pins. A `wasm-bindgen` crate of another version than the command line tool fails the build.
- `src/tasks.rs`: what the app does, through the public SDK only. It runs natively too, and its tests run there.
- `src/worker.rs`: the export to JavaScript. The SDK's futures need no runtime in the browser, and they are not `Send`: each call clones the `Db`, which shares its state, and awaits on the worker's event loop through `wasm_bindgen_futures::future_to_promise`.
- `web/worker.js`: a module worker that loads the glue `wasm-bindgen` wrote and answers the page's calls. `web/main.js` starts it and gives the page `window.tasks(method, ...args)`.

`node --test 'apps/tasks-rust-browser/e2e/*.e2e.mjs'` builds everything and runs the two contexts in Chromium; `SDK_BROWSER_ENGINE=firefox` or `webkit` picks another engine. The workflow `browser-view.yml` runs it in all three.
