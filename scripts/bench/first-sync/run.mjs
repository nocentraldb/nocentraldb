// The first-sync benchmark (NOC-632): for each size, a writer fills one
// space on a local relay (ncdb-relay on SQLite) with rich-text changes of
// the shape NOC-546 item 7 measured, then fresh devices, native (the Rust
// SDK) and in Chromium (the TypeScript SDK), sync the space from the start.
// Each reports the time to download, the time to fold, and peak memory.
// See README.md.
//
//   node scripts/bench/first-sync/run.mjs [--changes 10000,50000,100000]
//     [--per-doc 1700] [--native 1] [--browser 1] [--skip-build]
//     [--out results.json]
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { cpus, tmpdir, totalmem } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { build, ROOT } from "../../sdk-browser/build.mjs";
import { buildRichText } from "../../sdk-browser/richTextCopy.mjs";
import { browserRun } from "./browser.mjs";
import { lock as benchLock } from "./lock.mjs";
import { startProxy } from "./proxy.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const TARGET = join(ROOT, "target", "bench");
const BENCH = join(TARGET, "release", "first-sync");
const RELAY = join(ROOT, "target", "release", "ncdb-relay");

const { values } = parseArgs({
  options: {
    changes: { type: "string", default: "10000,50000,100000" },
    "per-doc": { type: "string", default: "1700" },
    native: { type: "string", default: "1" },
    browser: { type: "string", default: "1" },
    "skip-build": { type: "boolean", default: false },
    out: { type: "string" },
  },
});
const sizes = values.changes.split(",").map(Number);
const perDoc = Number(values["per-doc"]);

const run = (command, args, options = {}) => {
  const result = spawnSync(command, args, {
    cwd: ROOT,
    stdio: "inherit",
    ...options,
  });
  if (result.status !== 0)
    throw new Error(`${command} ${args.join(" ")} failed`);
};

if (!values["skip-build"]) {
  build();
  buildRichText();
  run("cargo", [
    "build",
    "--locked",
    "--release",
    "-p",
    "ncdb-relay-server",
    "--bin",
    "ncdb-relay",
  ]);
  run("cargo", ["build", "--locked", "--release", "--target-dir", TARGET], {
    cwd: HERE,
    env: { ...process.env, RUSTFLAGS: "--cfg ncdb_rich_text" },
  });
}

/** A child that answers one line per command, as browser_peer does. */
const lines = (child) => {
  const reader = createInterface({ input: child.stdout });
  const queued = [];
  const waiting = [];
  reader.on("line", (line) =>
    (waiting.shift() ?? ((l) => queued.push(l)))(line),
  );
  child.on("exit", (code) => {
    for (const next of waiting.splice(0)) next(`err exited ${code}`);
  });
  return {
    next: () =>
      queued.length > 0
        ? Promise.resolve(queued.shift())
        : new Promise((done) => waiting.push(done)),
    send: (line) => child.stdin.write(`${line}\n`),
  };
};

/** The next line, which must start with `word`; the rest of it. */
const expect = async (io, word) => {
  const line = await io.next();
  if (!line.startsWith(`${word} `) && line !== word)
    throw new Error(`expected ${word}, got: ${line}`);
  return line.slice(word.length + 1);
};

/** The digest src/memory.rs computes: FNV-1a 64 over each part and a zero byte. */
const digest = (parts) => {
  let hash = 0xcbf29ce484222325n;
  for (const part of parts) {
    for (const byte of [...Buffer.from(part, "utf8"), 0]) {
      hash ^= BigInt(byte);
      hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn;
    }
  }
  return hash.toString(16).padStart(16, "0");
};

const work = mkdtempSync(join(tmpdir(), "first-sync-"));
const lockFile = join(work, "bench.lock.json");
const lock = benchLock();
writeFileSync(lockFile, JSON.stringify(lock));
const results = [];

for (const changes of sizes) {
  const dir = mkdtempSync(join(work, `relay-${changes}-`));
  const serve = spawn(
    BENCH,
    [
      "serve",
      "--lock",
      lockFile,
      "--relay-bin",
      RELAY,
      "--dir",
      dir,
      "--changes",
      String(changes),
      "--per-doc",
      String(perDoc),
    ],
    { stdio: ["pipe", "pipe", "inherit"] },
  );
  const writer = lines(serve);
  const ready = JSON.parse(await expect(writer, "ready"));
  console.error(
    `first-sync: ${changes} changes written in ${ready.pushedSeconds} s; log ${ready.log.frames} frames, ${ready.log.bytes} bytes`,
  );
  const add = async (invitation) => {
    writer.send(`add ${invitation}`);
    await expect(writer, "ok");
  };
  const result = { changes, ready, native: [], browser: [] };

  for (let i = 0; i < Number(values.native); i++) {
    const proxy = await startProxy(ready.relay);
    const home = mkdtempSync(join(work, "native-"));
    const reader = spawn(
      BENCH,
      [
        "reader",
        "--lock",
        lockFile,
        "--relay",
        proxy.url,
        "--dir",
        home,
        "--space",
        ready.space,
        "--tasks",
        ready.tasks.join(","),
      ],
      { stdio: ["pipe", "pipe", "inherit"] },
    );
    const io = lines(reader);
    await add(await expect(io, "invitation"));
    proxy.start();
    io.send("go");
    const got = JSON.parse(await expect(io, "result"));
    const split = proxy.split(got.syncSeconds * 1000);
    reader.stdin.end();
    await proxy.close();
    rmSync(home, { recursive: true, force: true });
    if (got.digest !== ready.digest)
      throw new Error(
        `native: the documents differ (${got.digest}, ${ready.digest})`,
      );
    result.native.push({ ...got, ...split });
    console.error(
      `first-sync: native ${changes}: ${JSON.stringify(result.native.at(-1))}`,
    );
  }

  for (let i = 0; i < Number(values.browser); i++) {
    const proxy = await startProxy(ready.relay);
    const got = await browserRun({
      relay: proxy.url,
      lock,
      ready,
      add,
      start: proxy.start,
    });
    const split = proxy.split(got.syncSeconds * 1000);
    await proxy.close();
    const { markdown, ...rest } = got;
    const same = digest(markdown) === ready.digest;
    if (!same)
      throw new Error(
        `browser: the documents differ (${digest(markdown)}, ${ready.digest})`,
      );
    result.browser.push({ ...rest, ...split });
    console.error(
      `first-sync: browser ${changes}: ${JSON.stringify(result.browser.at(-1))}`,
    );
  }

  writer.send("quit");
  await new Promise((done) => serve.on("exit", done));
  rmSync(dir, { recursive: true, force: true });
  results.push(result);
}
rmSync(work, { recursive: true, force: true });

const machine = {
  cpu: cpus()[0]?.model,
  cores: cpus().length,
  memoryGb: Math.round(totalmem() / 1e9),
  node: process.version,
  rustc: spawnSync("rustc", ["--version"], {
    cwd: ROOT,
    encoding: "utf8",
  }).stdout.trim(),
};
const report = { machine, perDoc, results };
if (values.out)
  writeFileSync(values.out, `${JSON.stringify(report, null, 2)}\n`);

const row = (changes, where, r) =>
  `| ${changes} | ${where} | ${r.syncSeconds.toFixed(1)} | ${r.downloadSeconds.toFixed(1)} | ${r.foldSeconds.toFixed(1)} | ${(r.bytesDown / 1e6).toFixed(1)} | ${r.peakMb.toFixed(0)} | ${(r.peakMb - r.rssBeforeMb).toFixed(0)} |`;
console.log(
  "| changes | device | first sync s | download s | fold s | MB down | peak RSS MB | peak − before MB |",
);
console.log("|---|---|---|---|---|---|---|---|");
for (const { changes, native, browser } of results) {
  for (const r of native) console.log(row(changes, "native", r));
  for (const r of browser) console.log(row(changes, "Chromium", r));
}
