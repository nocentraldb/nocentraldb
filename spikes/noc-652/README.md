# NOC-652 spike: OPFS sync access handles in WebKitGTK

Throwaway spike scripts. Nothing here is product code, and nothing here runs in
`pnpm gates`.

## What is here

| File                                      | What it does                                                                                                                                                                                                                                    |
| ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `host.py`                                 | A minimal WebKitGTK 6.0 host (Python GObject, GTK 4). It serves `page/` on `http://127.0.0.1:8652` and turns on WebKit features (by default `FileSystem`, `AccessHandle` and `StorageAPI`, as the report did). It prints what the page reports. |
| `run.sh`                                  | Runs `host.py` under Xvfb and prints one JSON line per report.                                                                                                                                                                                  |
| `page/index.html`, `page/probe-worker.js` | The OPFS probe: `getDirectory`, `getFileHandle`, `createSyncAccessHandle` and a second attempt, run in a dedicated worker.                                                                                                                      |
| `bench/`                                  | A standalone wasm crate (not a workspace member). It runs the same SQLite work on `memory`, `relaxed-idb` (IndexedDB) and `opfs-sahpool` (OPFS).                                                                                                |
| `page/bench.html`, `page/bench-worker.js` | Run the bench once per VFS and phase, each in a fresh worker.                                                                                                                                                                                   |
| `chromium-bench.mjs`                      | Runs the same bench in the pre-installed Chromium, for comparison.                                                                                                                                                                              |

## Running it (Ubuntu 24.04)

```sh
apt-get install -y --no-install-recommends gir1.2-webkit-6.0 libwebkitgtk-6.0-4 \
  python3-gi gir1.2-gtk-4.0 xvfb xauth
# python3.12 is the interpreter that python3-gi is built for on 24.04
spikes/noc-652/run.sh                                  # the probe
cargo install wasm-bindgen-cli --version =0.2.130 --locked --root target/tools
(cd spikes/noc-652/bench && cargo build --release --target wasm32-unknown-unknown)
target/tools/bin/wasm-bindgen --target web --out-dir spikes/noc-652/page/pkg \
  spikes/noc-652/bench/target/wasm32-unknown-unknown/release/noc652_bench.wasm
spikes/noc-652/run.sh --page 'bench.html?single=500&batch=10000&blobMb=20' --timeout 240
node spikes/noc-652/chromium-bench.mjs 'single=500&batch=10000&blobMb=20'
# relaxed-idb after a hard kill: write, SIGKILL every WebKit process, reopen
spikes/noc-652/run.sh --data-dir /tmp/k --kill-after-report \
  --page 'bench.html?vfs=relaxed-idb&phases=write&single=50&batch=1000&blobMb=2&flushMs=0'
spikes/noc-652/run.sh --data-dir /tmp/k --page 'bench.html?vfs=relaxed-idb&phases=reopen&flushMs=0'
```

The results and their reading are in `RESULTS.md` and in the comment on NOC-652.
