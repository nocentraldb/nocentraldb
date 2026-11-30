// Measures where the time of `nc.open` goes when a browser reopens a page
// with a warm local store (NOC-693): the TypeScript SDK in a normal window
// on a profile of its own (engine.mjs), with the local relay. For each
// size in `--changes`, it writes that many small changes into one space,
// one task each, with the relay reachable, waits until the relay confirmed
// them, and closes the browser. It then starts the browser again on the
// same profile, once per relay case, loads the page and opens the
// database, as a person who closes and reopens the browser does:
//
// - `reachable`: the relay that holds the changes;
// - `unreachable`: a port where nothing listens, so the WebSocket fails;
// - `silent`: a port that accepts the connection and never answers.
//
// Each reopen gives the time of each phase, in milliseconds from the
// moment the page calls `nc.open`: the worker's start, the WebAssembly's
// compile and init, each step of the core's open (the marks of
// ncdb_core::open_marks, which the measurement turns on in its copy of
// worker.js), `nc.open` resolving, a first query, and the relay
// connection. It serves a copy of the package whose worker.js sets the
// marks' array and records the WebAssembly's init; the package itself is
// unchanged.
//
//   node scripts/sdk-browser/build.mjs
//   node scripts/sdk-browser/measure-reopen.mjs --changes 1000,10000,50000
//
// SDK_BROWSER_ENGINE names the engine, as for the e2e files. Not a test.
import {
  cpSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { chromium, firefox, webkit } from "playwright";
import { DIST, LOCK } from "./build.mjs";
import { engine } from "./engine.mjs";
import { startRelay } from "./relay.mjs";
import { startServer } from "./server.mjs";

const { values } = parseArgs({
  options: {
    changes: { type: "string", default: "1000,10000,50000" },
    cases: { type: "string", default: "reachable,unreachable,silent" },
    json: { type: "boolean", default: false },
  },
});
const sizes = values.changes.split(",").map(Number);
for (const size of sizes) {
  if (!Number.isInteger(size) || size <= 0) {
    throw new Error("--changes takes positive integers, comma-separated");
  }
}
const cases = values.cases.split(",");

/** Prepended to worker.js: turns the core's open marks on and marks the worker's start and the WebAssembly's init. */
const PROBE = `{
  self.__ncdbOpenMarks = [["worker.start", performance.now()]];
  const at = (name) => self.__ncdbOpenMarks.push([name, performance.now()]);
  const done = (result) => { at("wasm.init"); return result; };
  const instantiate = WebAssembly.instantiate;
  const streaming = WebAssembly.instantiateStreaming;
  WebAssembly.instantiate = (...args) => instantiate.apply(WebAssembly, args).then(done);
  WebAssembly.instantiateStreaming = (...args) => streaming.apply(WebAssembly, args).then(done);
}
`;

/** The test lock's tasks, as an app declares them (as measure-open.mjs does). */
const MODEL = `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      urgent: nc.boolean(),
      tags: nc.set(nc.string()),
    },
    {
      indexes: {
        byPriority: nc.index(["priority"]),
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
        open: nc.index(["status", "priority"], { equal: 1, scope: "space" }),
      },
    },
  ),
})`;

const TYPES = { chromium, firefox, webkit };
const lock = JSON.parse(readFileSync(LOCK, "utf8"));
const dist = mkdtempSync(join(tmpdir(), "measure-reopen-sdk-"));
cpSync(DIST, dist, { recursive: true });
const worker = join(dist, "worker.js");
writeFileSync(worker, PROBE + readFileSync(worker, "utf8"));
const server = await startServer({ port: 0, dist });

/** A port that accepts connections and never answers on them. */
const silent = await new Promise((resolve) => {
  const sockets = new Set();
  const listener = createServer((socket) => {
    sockets.add(socket);
    socket.on("error", () => {});
  });
  listener.listen(0, "127.0.0.1", () =>
    resolve({
      url: `ws://127.0.0.1:${listener.address().port}`,
      close: () => {
        for (const socket of sockets) socket.destroy();
        listener.close();
      },
    }),
  );
});

/** A port where nothing listens. */
const unreachable = await new Promise((resolve) => {
  const listener = createServer();
  listener.listen(0, "127.0.0.1", () => {
    const { port } = listener.address();
    listener.close(() => resolve(`ws://127.0.0.1:${port}`));
  });
});

/** Starts the browser on the profile `dir` and loads the page. */
const start = async (dir) => {
  const context = await TYPES[engine].launchPersistentContext(dir, {});
  const page = context.pages()[0] ?? (await context.newPage());
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  return { context, page };
};

/** Writes `count` changes of one task each into a new space, waits until the relay confirmed them, and closes the database. */
const fill = (page, relay, count) =>
  page.evaluate(
    async ({ lock, relay, count, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "reopened", relay });
      const space = await db.spaces.create();
      // Up to 200 writes in flight: each is a change of its own.
      for (let start = 0; start < count; start += 200) {
        const writes = [];
        for (let i = start; i < Math.min(start + 200, count); i++) {
          writes.push(
            space.write((tx) => {
              tx.create(model.tasks, {
                title: `Task ${i}`,
                status: "open",
                priority: i % 5,
              });
            }),
          );
        }
        await Promise.all(writes);
      }
      const deadline = Date.now() + 600_000;
      while (db.sync.current().unconfirmed > 0 && Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
      const left = db.sync.current().unconfirmed;
      await db.close();
      return { space: space.id, unconfirmed: left };
    },
    { lock, relay, count, MODEL },
  );

/** Opens the database with `relay`, and gives each phase's time from the call of `nc.open`, in milliseconds. */
const reopen = async (page, relay, space) => {
  const pagePhases = await page.evaluate(
    async ({ lock, relay, space, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const origin = performance.timeOrigin;
      const at = () => performance.timeOrigin + performance.now();
      const called = at();
      const db = await nc.open({ model, lock, name: "reopened", relay });
      const opened = at();
      const held = await db.spaces.get(space);
      const items = await held.find(
        model.tasks.indexes.open.equal("open").take(20),
      );
      const queried = at();
      // The connection, for at most 30 s.
      let connected = null;
      const deadline = Date.now() + 30_000;
      while (Date.now() < deadline) {
        if (db.sync.current().connection === "connected") {
          connected = at();
          break;
        }
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      window.db = db;
      return {
        origin,
        called,
        opened,
        queried,
        connected,
        items: items.items.length,
        sync: db.sync.current(),
      };
    },
    { lock, relay, space, MODEL },
  );
  const core = page.workers().find((w) => w.url().endsWith("/worker.js"));
  const { origin: workerOrigin, marks } = await core.evaluate(() => ({
    origin: performance.timeOrigin,
    marks: self.__ncdbOpenMarks,
  }));
  const since = (absolute) =>
    absolute === null ? null : Math.round(absolute - pagePhases.called);
  const phases = marks.map(([name, now]) => [name, since(workerOrigin + now)]);
  phases.push(["nc.open resolved", since(pagePhases.opened)]);
  phases.push(["first query", since(pagePhases.queried)]);
  phases.push(["relay connected", since(pagePhases.connected)]);
  await page.evaluate(() => window.db.close());
  return { phases, items: pagePhases.items, sync: pagePhases.sync };
};

const results = [];
const relay = await startRelay();
try {
  for (const size of sizes) {
    const dir = mkdtempSync(join(tmpdir(), "measure-reopen-profile-"));
    try {
      const first = await start(dir);
      const began = Date.now();
      const { space, unconfirmed } = await fill(first.page, relay.url, size);
      const written = (Date.now() - began) / 1000;
      await first.context.close();
      for (const name of cases) {
        const url = { reachable: relay.url, unreachable, silent: silent.url }[
          name
        ];
        const again = await start(dir);
        const { phases, items, sync } = await reopen(again.page, url, space);
        await again.context.close();
        results.push({ engine, size, relay: name, phases, items, sync });
        if (!values.json) {
          console.log(
            `\n${engine}, ${size} changes (written in ${written.toFixed(0)} s, ${unconfirmed} unconfirmed), relay ${name}: ${items} items, sync ${sync.connection}`,
          );
          let previous = 0;
          for (const [phase, ms] of phases) {
            const step = ms === null ? "" : `+${ms - previous}`;
            console.log(
              `  ${phase.padEnd(28)} ${String(ms ?? "—").padStart(7)} ms ${step.padStart(8)}`,
            );
            if (ms !== null && phase !== "relay connected") previous = ms;
          }
        }
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
  if (values.json) console.log(JSON.stringify(results, null, 2));
} finally {
  relay.stop();
  silent.close();
  await server.close();
  rmSync(dist, { recursive: true, force: true });
}
