// End to end (NOC-439): a write of one object costs about the same at
// 20,000 objects as at 2,000, in a normal window. After every write the SDK
// reads the status of each space a handle follows and the durability
// report, and both read their log by a pass over it. In Chromium, a
// one-object write cost 6 ms at 2,000 objects and 13 ms at 20,000, and
// A consumer using NoCentralDB measured about 60 ms at 60,000 on 0.1.0-beta.1. The space
// status and the durability report now keep what they read, and this test
// keeps the cost flat.
//
// It writes 20,000 objects one write each, about two minutes in Chromium,
// and compares the cost of the writes from 18,000 to 20,000 with that of
// the writes from 2,000 to 4,000, after the first writes have warmed the
// core up. A pass over the log doubled it; the test allows half again.
// A window's cost is the median of the means of its chunks of 100 writes,
// and a late window that is not flat is measured once more, 2,000 writes
// further on, before the test fails (../writeCost.mjs, NOC-705).
// The window is a normal one on a fresh profile (engine.mjs): an
// off-the-record context keeps OPFS in memory and is about 13 times
// slower.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser-long` and the long job of browser-view.yml run it
// (NOC-448).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "../build.mjs";
import { launch } from "../engine.mjs";
import { startServer } from "../server.mjs";
import { FACTOR, grows, REMEASURES, windowCost } from "../writeCost.mjs";

let server;
let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
  else build();
  server = await startServer({ port: 0 });
  browser = await launch();
});

after(async () => {
  await browser?.close();
  await server?.close();
});

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

const MODEL = `nc.model({
  tasks: nc.collection({ title: nc.string(), priority: nc.int() }),
})`;

/** The objects written, one write each. */
const OBJECTS = 20_000;
/** The writes of a window. */
const WINDOW = 2_000;
/** The writes each chunk mean is taken over. */
const CHUNK = 100;

test("a one-object write costs about the same at 20,000 objects as at 2,000", async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);

  // Opens the database and keeps it, with a function that writes the next
  // windows, one object a write, and returns each window's chunk means.
  await opened.evaluate(
    async ({ lock, MODEL, WINDOW, CHUNK }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "write-cost" });
      const project = await db.spaces.create();
      let written = 0;
      window.writeCost = {
        db,
        async windows(count) {
          const windows = [];
          for (let w = 0; w < count; w++) {
            const chunks = [];
            let start = performance.now();
            for (let c = 0; c < WINDOW; c++) {
              written++;
              const i = written;
              await project.write((tx) => {
                tx.create(model.tasks, { title: `task ${i}`, priority: i % 5 });
              });
              if (written % CHUNK === 0) {
                const now = performance.now();
                chunks.push((now - start) / CHUNK);
                start = now;
              }
            }
            windows.push(chunks);
          }
          return windows;
        },
      };
    },
    { lock, MODEL, WINDOW, CHUNK },
  );
  const windows = (count) =>
    opened.evaluate((count) => window.writeCost.windows(count), count);

  const measured = await windows(OBJECTS / WINDOW);
  const early = measured[1];
  const lates = [measured[measured.length - 1]];
  // A late window that is not flat is measured once more (../writeCost.mjs).
  while (lates.length <= REMEASURES && grows(early, lates)) {
    lates.push(...(await windows(1)));
  }
  await opened.evaluate(() => window.writeCost.db.close());

  const costs = lates.map(
    (late, i) =>
      `${windowCost(late).toFixed(2)} ms at ${OBJECTS + i * WINDOW} objects`,
  );
  assert.ok(
    !grows(early, lates),
    `a write took ${costs.join(" and ")}, against ${windowCost(early).toFixed(2)} ms at ${2 * WINDOW}: more than ${FACTOR} times`,
  );
  assert.deepEqual(errors, []);
});
