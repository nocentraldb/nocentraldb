# First sync of a rich-text-heavy space (NOC-632)

A benchmark, not a test: no gate runs it. It answers how long a new device
takes to download and fold a space whose log is mostly rich-text changes,
and how much memory it needs to do that. NOC-546 needs this number to decide
whether compaction in Q3 2027 comes late enough.

## What it does

For each size (10k, 50k and 100k changes by default):

1. **The relay.** `ncdb-relay` (release build) starts on a fresh SQLite
   database on 127.0.0.1.
2. **The writer** (`first-sync serve`) is a Rust SDK database in memory,
   driven through the bridge the TypeScript SDK's worker uses. It creates
   one space. Into that space it types documents the way NOC-546 item 7
   measured, and writes each update with `richText.open` and
   `richText.write`, as the editor binding does (`src/typing.rs`):
   - a `paragraph` holding an XmlText in the root fragment `default`;
   - one insert per keystroke, 120–330 ms apart, with thinking pauses
     between words and sentences, and a new paragraph now and then;
   - bold on about 3% of words;
   - the binding's write rule: a write after 500 ms without an edit, or
     2000 ms after the first unwritten edit.

   Time is simulated, so writing costs no waiting. By default each document
   gets 1,700 changes, about one hour of typing (`--per-doc`). The writer
   waits until the relay holds every change.
3. **A fresh native device** (`first-sync reader`) is the Rust SDK's public
   API, on disk, under a key file, with an account of its own. The writer
   adds it as a reader. It then syncs until the space's status says
   `initialSyncComplete` and `behind == 0`. It reads every document back
   and compares their Markdown with the writer's.
4. **A fresh device in Chromium** is the TypeScript SDK in a fresh headless
   Chromium. Its core is built with `--cfg ncdb_rich_text`
   (`scripts/sdk-browser/richTextCopy.mjs`), and the device keeps its copy
   on OPFS. It runs the same steps through `nc.open`, `db.invitation`,
   `space.status` and `space.get`.

Each device reaches the relay through a TCP proxy (`proxy.mjs`). The SDK
pulls a page, waits for the answer, folds it, and only then pulls the next
one (`crates/nocentraldb/src/sync/session.rs`, `pull`). The proxy splits
the first sync's wall time on that rhythm:

- **Download** is the time from each request to the last byte of its
  answer: the relay and the network.
- **Fold** is the rest: time on the device, which covers decoding,
  verifying the signature, decrypting and folding into SQLite.

Pings and acknowledgements fall into the same split, so the split is an
estimate.

**Memory.** For the native device, memory is the peak resident memory of
its own process (`VmHWM`). For Chromium, it is the highest peak resident
memory of a renderer process. The page, the SDK's worker and its
WebAssembly memory all live in that process. Both are read from `/proc`,
so the benchmark runs on Linux only. "Before" is the resident memory once
the database is open, before the sync starts.

## How to run it

```sh
pnpm install
cargo install wasm-bindgen-cli --version =0.2.130 --locked --root target/tools   # or: moon run repo:wasm-runner
node scripts/bench/first-sync/run.mjs                    # 10k, 50k, 100k; native and Chromium
node scripts/bench/first-sync/run.mjs --changes 10000 --per-doc 10000   # every change in one document
```

The options:

- `--changes a,b,c` sets the sizes.
- `--per-doc n` sets how many changes each document gets.
- `--native n` and `--browser n` set the runs per size. `0` skips a device.
- `--skip-build` reuses the last build.
- `--out file.json` writes every number as JSON.

The first run builds the following:

- the SDK package and its rich-text copy;
- `ncdb-relay` in release mode;
- the benchmark itself, in its own Cargo workspace, into `target/bench`
  with `RUSTFLAGS="--cfg ncdb_rich_text"`.

## Limits

- **Download time** is measured against a relay on the same machine, so it
  shows the relay's cost and not a real network's. The bytes column gives
  what a real link has to carry: for example, MB down × 8 / 50 is the
  seconds on a 50 Mbit/s link.
- **One writer, no deletions.** Deletions add operations, not changes, and
  two people typing at once double the count of changes, as item 7 says.
- **Timing is simulated.** It gives about 26 changes and 11 KB of log per
  minute of typing, close to item 7's typical profile (27.3 changes and
  12.1 KB). The frames are 315 B at the smallest, 445 B at the median and
  955 B at the largest, as item 7 measured.
- **Chromium memory** is the whole renderer process, page included, not
  only the WebAssembly heap.
