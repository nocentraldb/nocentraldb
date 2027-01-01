// End to end (NOC-755, NOC-1109): a second device catches up on 5,000
// small changes of another device in a normal window (../catchUp.mjs), in
// at most LIMIT times the time the first device took to write them, and
// within a minute in any case (../catchUpLimit.mjs says why the limit is
// relative to the writes, and what that does and does not catch).
//
// The cause of NOC-755 was a commit per change, two in fact: the sync
// folded each pulled change in a transaction of its own and then recorded
// its relay position in another, and with `synchronous = FULL` each commit
// waits for OPFS. In Chromium on four cores, 5,000 changes took 38 s that
// way, about as long as writing them, and take about 6 s since a pull page
// commits once: a ratio near 1 against limits of 0.16 to 0.30.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser-long` and the long job of browser-view.yml run it
// (NOC-448). ../../sdk-browser-catch-up-limit.test.mjs tests the verdict.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { build, prebuilt } from "../build.mjs";
import { catchUp } from "../catchUp.mjs";
import { judge, LIMIT } from "../catchUpLimit.mjs";
import { engine, launch } from "../engine.mjs";
import { startServer } from "../server.mjs";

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

/** The changes the first device writes. */
const COUNT = 5_000;

test(`a second device reads 5,000 small changes in at most ${LIMIT[engine]} times the time they took to write`, async () => {
  const { firstMs, lastMs, writeMs, perSecond, errors } = await catchUp({
    browser,
    server,
    count: COUNT,
  });
  console.log(
    `first readable ${(firstMs / 1000).toFixed(1)} s, all readable ${(lastMs / 1000).toFixed(1)} s, ${perSecond.toFixed(0)} changes/s; ` +
      `the writes took ${(writeMs / 1000).toFixed(1)} s, catch-up / writes ${(lastMs / writeMs).toFixed(3)}`,
  );
  assert.deepEqual(errors, []);
  assert.equal(judge(engine, { lastMs, writeMs }), null);
});
