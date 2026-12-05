// Reading right after one erasure, in the browser (NOC-775): a consumer
// app's browser test, under Vitest browser mode on 0.2.0-beta.2, erased
// one person, deleted the person, and then ran some 40 `find`s at once
// for an export. Once in CI the reads stood still for 30 s, and the
// `db.close()` after them did not return either.
//
// The cause is NOC-742's. The worker follows the status of every space
// the page holds a handle of, and on 0.2.0-beta.2 a provisional erasure's
// age, which grows with the clock, counted as a change of that status.
// Woken by a write, the worker's event loop took the changed statuses and
// looked again; whenever a turn took longer than the millisecond the age
// counts in, it found a change on every turn and never waited again. The
// worker stood still, and every call behind it, `close()` too. A turn
// reads the status of every followed space, so it is slower the more
// spaces the page holds; a loaded runner makes it slower too. Fixed by
// #616 (NOC-742): a status that differs only in that age is the same.
//
// The test does what the consumer's test does, on the model of
// eraseAgain/model.ts: a person in each of 20 spaces, each space with a
// handle; one more person erased (read, `db.erasureRequest`,
// `db.account.signOff`, `db.erase`) and then deleted; then 40 reads at
// once, `db.find` over the index and `space.get` in each space; then
// `db.close()`. Each step must finish within a bound far above what it
// costs and far below a stall, or the page gives up on it, so that a
// stall fails the test instead of its timeout. On 0.2.0-beta.2 the
// erasure did not return within 20 s in this harness, with some 8,000
// status events sent.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, in each
// engine.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { build, prebuilt, ROOT } from "./build.mjs";
import { engine, launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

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

const lock = JSON.parse(
  readFileSync(
    join(ROOT, "scripts", "sdk-browser", "eraseAgain", "model.lock.json"),
    "utf8",
  ),
);

/** eraseAgain/model.ts. */
const MODEL = `nc.model({
  people: nc.collection(
    {
      name: nc.string().personal({ person: "self" }),
      archived: nc.boolean(),
    },
    { indexes: { byName: nc.index(["archived", "name"]) } },
  ),
})`;

/** How many spaces the page holds handles of, as an app holds a space per subject. */
const SPACES = 20;

/** How many reads run at once, as the consumer's export runs 30 to 50 `find`s. */
const READS = 40;

/** The longest a step may take, in milliseconds: each costs well under a second, the stall cost 30 s and more. */
const BOUND = 10000;

test(`${READS} reads at once and db.close() right after one erasure in one of ${SPACES} spaces finish within a bound`, async () => {
  const context = await browser.newContext();
  const opened = await context.newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  const result = await opened.evaluate(
    async ({ lock, MODEL, SPACES, READS, BOUND }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      /** How long `promise` took in milliseconds, or `null` when it did not settle within the bound. */
      const timed = async (promise) => {
        const started = performance.now();
        const settled = await Promise.race([
          promise.then(() => true),
          new Promise((resolve) => setTimeout(resolve, BOUND, false)),
        ]);
        return settled ? performance.now() - started : null;
      };
      const db = await nc.open({ model, lock, name: "export" });
      const spaces = [];
      for (let n = 0; n < SPACES; n += 1) {
        const space = await db.spaces.create();
        const { ids } = await space.create(model.people, {
          name: `Person ${n}`,
          archived: false,
        });
        spaces.push({ space, id: ids[0] });
      }
      const [{ space: first }] = spaces;
      const {
        ids: [anna],
      } = await first.create(model.people, { name: "Anna", archived: false });
      const request = await db.erasureRequest(
        await first.get(model.people, anna),
      );
      const { signOffs } = await db.account.signOff(request);
      const steps = { erase: null, delete: null, reads: null, close: null };
      steps.erase = await timed(db.erase(request, signOffs));
      if (steps.erase === null) return steps;
      steps.delete = await timed(first.delete(model.people, anna));
      if (steps.delete === null) return steps;
      const reads = [];
      for (let n = 0; n < READS; n += 1) {
        const { space, id } = spaces[n % SPACES];
        reads.push(
          n % 2 === 0
            ? db.find(model.people.indexes.byName)
            : space.get(model.people, id),
        );
      }
      steps.reads = await timed(Promise.all(reads));
      if (steps.reads === null) return steps;
      steps.close = await timed(db.close());
      return steps;
    },
    { lock, MODEL, SPACES, READS, BOUND },
  );
  const ms = (took) =>
    took === null ? "not within the bound" : `${Math.round(took)} ms`;
  console.log(
    `${engine}: ${Object.entries(result)
      .map(([step, took]) => `${step} ${ms(took)}`)
      .join(", ")}`,
  );
  for (const [step, took] of Object.entries(result)) {
    assert.notEqual(took, null, `${step} did not finish within ${BOUND} ms`);
  }
  assert.deepEqual(errors, []);
  await context.close();
});
