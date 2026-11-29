// The fresh device in Chromium: the TypeScript SDK, its core built with
// rich text (scripts/sdk-browser/richTextCopy.mjs), on OPFS, in a fresh
// browser per run. Peak memory is the highest peak resident memory of a
// renderer process, read from /proc as scripts/sdk-browser/measure-memory.mjs
// reads it: the page, the SDK's worker and its WebAssembly memory all live
// in that process. Linux only.
import { readdirSync, readFileSync } from "node:fs";
import { launch } from "../../sdk-browser/engine.mjs";
import { RICH_TEXT_DIST } from "../../sdk-browser/richTextCopy.mjs";
import { startServer } from "../../sdk-browser/server.mjs";
import { MODEL } from "./lock.mjs";

/** The highest peak, and the highest current, resident memory of a renderer process, in MB. */
const renderer = () => {
  let peak = 0;
  let now = 0;
  for (const pid of readdirSync("/proc").filter((p) => /^\d+$/.test(p))) {
    try {
      const command = readFileSync(`/proc/${pid}/cmdline`, "utf8");
      if (!command.includes("--type=renderer")) continue;
      const status = readFileSync(`/proc/${pid}/status`, "utf8");
      const kb = (name) =>
        Number(status.match(new RegExp(`${name}:\\s+(\\d+)`))?.[1] ?? 0);
      peak = Math.max(peak, (kb("VmHWM") * 1024) / 1e6);
      now = Math.max(now, (kb("VmRSS") * 1024) / 1e6);
    } catch {
      // The process ended while it was read.
    }
  }
  return { peak, now };
};

/**
 * One fresh browser device's first sync of `ready.space` through `relay`.
 * `add(invitation)` has the writer add it; `start()` starts the proxy's
 * clock. Resolves to the timings, memory and the documents' Markdown.
 */
export const browserRun = async ({ relay, lock, ready, add, start }) => {
  const server = await startServer({ port: 0, dist: RICH_TEXT_DIST });
  const browser = await launch();
  try {
    const page = await (await browser.newContext()).newPage();
    const errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    await page.goto(`${server.url}/`);
    await page.waitForFunction(() => window.ready === true);
    const invitation = await page.evaluate(
      async ({ lock, MODEL, relay }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const db = await nc.open({ model, lock, name: "first-sync", relay });
        await db.sync.pause();
        window.bench = { db, model };
        return String(await db.invitation());
      },
      { lock, MODEL, relay },
    );
    await add(invitation);
    const before = renderer();
    start();
    const synced = await page.evaluate(
      async ({ space: id }) => {
        const { db } = window.bench;
        const started = performance.now();
        await db.sync.resume();
        let seen = null;
        for (;;) {
          let space = null;
          try {
            space = await db.spaces.get(id);
          } catch {
            // Not held yet.
          }
          if (space) {
            seen ??= performance.now() - started;
            const status = space.status.current();
            if (status.initialSyncComplete && status.behind === 0) {
              window.bench.space = space;
              return {
                seenSeconds: seen / 1000,
                syncSeconds: (performance.now() - started) / 1000,
                status,
              };
            }
          }
          await new Promise((done) => setTimeout(done, 5));
        }
      },
      { space: ready.space },
    );
    const after = renderer();
    const read = await page.evaluate(
      async ({ tasks }) => {
        const { db, model, space } = window.bench;
        const started = performance.now();
        const markdown = [];
        for (const id of tasks) {
          markdown.push((await space.get(model.tasks, id))?.body ?? "");
        }
        const readSeconds = (performance.now() - started) / 1000;
        await db.sync.pause();
        await db.close();
        const { usage } = await navigator.storage.estimate();
        return { markdown, readSeconds, usage };
      },
      { tasks: ready.tasks },
    );
    const count = (map) =>
      Object.values(map ?? {}).reduce((a, b) => a + Number(b), 0);
    return {
      seenSeconds: synced.seenSeconds,
      syncSeconds: synced.syncSeconds,
      readSeconds: read.readSeconds,
      rssBeforeMb: before.now,
      rssAfterMb: after.now,
      peakMb: renderer().peak,
      parked: count(synced.status.parked),
      rejected: count(synced.status.rejected),
      diskBytes: read.usage,
      markdown: read.markdown,
      errors,
    };
  } finally {
    await browser.close();
    await server.close();
  }
};
