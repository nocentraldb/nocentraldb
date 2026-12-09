// Measures what one open space of small changes keeps in a browser tab's
// core (NOC-691): the TypeScript SDK in a normal window on a fresh profile
// (engine.mjs) writes `--changes` tasks of the bulk import measurement
// into one space, one task to a write, online, and waits until the local
// relay holds them. The tab then loads the page again, which starts a new
// worker and a new core, and reports the core's WebAssembly memory after
// each step: once it opened and closed a new, empty database, the core
// without the space; after it opens the database without a relay and
// reads the space; after it opens it again syncing with the relay and the
// relay holds every change (a first sync); and after `--more` more tasks,
// one to a write, which the relay holds too. WebAssembly memory never
// shrinks, so each number is the most the core held up to that step.
// It also reports how many writes a second the tab made: over the first
// and the last thousand of `--changes`, and over the `--more` (NOC-824).
//
// As measure-open.mjs does, it serves a copy of the package whose worker.js
// keeps the core's WebAssembly memory where Playwright can read it; the
// package itself is unchanged. `--device` names a Playwright device, such
// as "iPhone 15", whose profile the window takes: its screen, user agent
// and touch, not its memory, so a phone's own limits are not measured.
//
//   node scripts/sdk-browser/build.mjs
//   node scripts/sdk-browser/measure-space.mjs --changes 81000
//   SDK_BROWSER_ENGINE=webkit node scripts/sdk-browser/measure-space.mjs --changes 10000 --device "iPhone 15"
//
// SDK_BROWSER_ENGINE names the engine, as for the e2e files. Not a test.
import {
  cpSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { devices } from "playwright";
import { DIST, LOCK } from "./build.mjs";
import { engine, launch } from "./engine.mjs";
import { startRelay } from "./relay.mjs";
import { startServer } from "./server.mjs";

const { values } = parseArgs({
  options: {
    changes: { type: "string", default: "81000" },
    more: { type: "string", default: "1000" },
    device: { type: "string" },
  },
});
const changes = Number(values.changes);
const more = Number(values.more);
if (!Number.isInteger(changes) || changes <= 0) {
  throw new Error("--changes takes a positive integer");
}
if (!Number.isInteger(more) || more < 0) {
  throw new Error("--more takes a whole number");
}
const profile = values.device === undefined ? {} : devices[values.device];
if (profile === undefined) {
  throw new Error(`--device ${values.device} is no Playwright device`);
}
// A device's profile names its browser; the engine stays SDK_BROWSER_ENGINE's.
const deviceOptions = { ...profile };
delete deviceOptions.defaultBrowserType;

/** Prepended to worker.js: keeps the core's WebAssembly memory as `self.coreMemory`. */
const PROBE = `{
  const keep = (result) => {
    const instance = result instanceof WebAssembly.Instance ? result : result.instance;
    self.coreMemory = instance.exports.memory;
    return result;
  };
  const instantiate = WebAssembly.instantiate;
  const streaming = WebAssembly.instantiateStreaming;
  WebAssembly.instantiate = (...args) => instantiate.apply(WebAssembly, args).then(keep);
  WebAssembly.instantiateStreaming = (...args) => streaming.apply(WebAssembly, args).then(keep);
}
`;

/** The test lock's tasks, as an app declares them. */
const MODEL = `nc.model({
  tasks: nc.collection({
    title: nc.string(),
    status: nc.oneOf(["open", "done"]),
    priority: nc.int(),
    estimate: nc.float(),
    urgent: nc.boolean(),
    tags: nc.set(nc.string()),
  }),
})`;

const lock = JSON.parse(readFileSync(LOCK, "utf8"));
const dist = mkdtempSync(join(tmpdir(), "measure-space-sdk-"));
cpSync(DIST, dist, { recursive: true });
const worker = join(dist, "worker.js");
writeFileSync(worker, PROBE + readFileSync(worker, "utf8"));
const server = await startServer({ port: 0, dist });
const browser = await launch(deviceOptions);
let relay;

/** Loads the page in `page`, which starts a new core, and gives it the model and helpers. */
const load = async (page) => {
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  await page.evaluate((MODEL) => {
    const { nc } = window;
    window.model = new Function("nc", `return ${MODEL}`)(nc);
    /** The records of examples/bulk_import of the crate nocentraldb. */
    window.task = (i) => ({
      title: `Imported task ${String(i).padStart(6, "0")}: follow up on the old record`,
      status: i % 3 === 0 ? "done" : "open",
      priority: i % 5,
      estimate: 0.5 * (i % 8),
      urgent: i % 10 === 0,
      tags: nc.add("imported", i % 2 === 0 ? "even" : "odd"),
    });
    /**
     * Writes `count` tasks into `space`, one to a write, and waits until
     * the relay holds them. Gives the writes a second over the first and
     * the last `timed` of them, as [count, rate] pairs, and how long each
     * of the first `timed` writes took, in milliseconds (NOC-855).
     */
    window.writeTasks = async (db, space, count, timed = 1000) => {
      const head = Math.min(timed, count);
      const tail = Math.min(timed, count - head);
      const times = [];
      const each = [];
      for (let i = 0; i < count; i++) {
        if (i === 0 || i === head || i === count - tail)
          times.push([i, performance.now()]);
        const start = performance.now();
        await space.create(window.model.tasks, window.task(i));
        if (i < head) each.push(performance.now() - start);
      }
      times.push([count, performance.now()]);
      const rate = (from, to) => {
        const [a, ta] = times.find(([i]) => i === from);
        const [b, tb] = times.find(([i]) => i === to);
        return [b - a, ((b - a) * 1000) / (tb - ta)];
      };
      const first = count === 0 ? [] : [rate(0, head)];
      const rates =
        tail === 0
          ? [first[0], first[0]]
          : [first[0], rate(count - tail, count)];
      for (;;) {
        const status = db.sync.current();
        if (status.refused > 0) throw new Error("the relay refused a change");
        if (status.connection === "connected" && status.unconfirmed === 0) {
          return [...rates, each];
        }
        await new Promise((resolve) => setTimeout(resolve, 200));
      }
    };
  }, MODEL);
};

/** The core's WebAssembly memory in bytes. */
const coreMemory = (page) =>
  page
    .workers()
    .find((w) => w.url().endsWith("/worker.js"))
    .evaluate(() => self.coreMemory.buffer.byteLength);

/** The writes after open in windows (NOC-855): the first on its own, then each 100. */
const printWindows = (each) => {
  console.log(`the first write after open took ${each[0].toFixed(0)} ms`);
  for (let from = 1; from < each.length; from += 100) {
    const window = each.slice(from, from + 100);
    const took = window.reduce((sum, ms) => sum + ms, 0);
    const to = from + window.length;
    console.log(
      `  writes ${String(from).padStart(4)}..${String(to).padEnd(4)} ${((window.length * 1000) / took).toFixed(1).padStart(7)}/s   slowest ${Math.max(...window).toFixed(1)} ms`,
    );
  }
};

const mib = (bytes) => `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
const perChange = (bytes, base) =>
  `${Math.round((bytes - base) / changes)} bytes a change`;

try {
  const page = await (await browser.newContext()).newPage();
  await load(page);
  const invitation = await page.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "measured" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  relay = await startRelay(["--allow-invitation", invitation]);
  const start = Date.now();
  const [space, [first, last]] = await page.evaluate(
    async ({ lock, url, changes }) => {
      const { nc, model } = window;
      const db = await nc.open({ model, lock, name: "measured", relay: url });
      const space = await db.spaces.create();
      const rates = await window.writeTasks(db, space, changes);
      await db.close();
      return [space.id, rates];
    },
    { lock, url: relay.url, changes },
  );
  const written = (Date.now() - start) / 1000;

  await load(page);
  // The worker starts with the first open: a new, empty database gives
  // the memory the core takes without the space.
  await page.evaluate(async (lock) => {
    const { nc, model } = window;
    await (await nc.open({ model, lock, name: "empty" })).close();
  }, lock);
  const base = await coreMemory(page);
  await page.evaluate(
    async ({ lock, space }) => {
      const { nc, model } = window;
      const db = await nc.open({ model, lock, name: "measured" });
      await db.spaces.get(space);
      await db.close();
    },
    { lock, space },
  );
  const opened = await coreMemory(page);
  await page.evaluate(
    async ({ lock, url, space }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name: "measured", relay: url });
      window.space = await window.db.spaces.get(space);
      await window.writeTasks(window.db, window.space, 0);
    },
    { lock, url: relay.url, space },
  );
  const synced = await coreMemory(page);
  const [moreRate, , each] = await page.evaluate(
    (more) => window.writeTasks(window.db, window.space, more, more),
    more,
  );
  const after = await coreMemory(page);

  const on = values.device === undefined ? "" : `, ${values.device} profile`;
  console.log(`${engine}${on}, ${changes} changes of one task each`);
  console.log(`written and held by the relay in:  ${written.toFixed(0)} s`);
  const perSecond = ([n, r]) => `${n}: ${r.toFixed(1)}/s`;
  console.log(`writes a second, the first ${perSecond(first)}`);
  console.log(`writes a second, the last ${perSecond(last)}`);
  console.log(`core memory, an empty database:    ${mib(base)}`);
  console.log(
    `after open:                         ${mib(opened)} (${perChange(opened, base)})`,
  );
  console.log(
    `after a first sync:                 ${mib(synced)} (${perChange(synced, base)})`,
  );
  console.log(
    `after ${more} more writes:${" ".repeat(Math.max(1, 15 - String(more).length))}${mib(after)}`,
  );
  if (moreRate !== undefined) {
    console.log(`writes a second, the ${perSecond(moreRate)}`);
    printWindows(each);
  }
} finally {
  await browser.close();
  await server.close();
  relay?.stop();
  rmSync(dist, { recursive: true, force: true });
}
