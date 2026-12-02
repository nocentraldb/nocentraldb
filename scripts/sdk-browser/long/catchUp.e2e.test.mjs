// End to end (NOC-755): a second device catches up on 5,000 small changes
// of another device within 20 s of syncing again, in a normal window
// (../catchUp.mjs). A consumer measured 25 to 30 changes a second; the
// ticket asks for 5,000 within a minute, at least 83 a second.
//
// The cause was a commit per change, two in fact: the sync folded each
// pulled change in a transaction of its own and then recorded its relay
// position in another, and with `synchronous = FULL` each commit waits for
// OPFS. In Chromium on four cores, 5,000 changes took 38 s that way, and
// take about 6 s since a pull page commits once. The guard allows a third
// of the ticket's minute, so a return to a commit per change fails it.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser-long` and the long job of browser-view.yml run it
// (NOC-448).
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { build, prebuilt } from "../build.mjs";
import { catchUp } from "../catchUp.mjs";
import { launch } from "../engine.mjs";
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
/** The longest the second device may take to read them all, in ms. */
const LONGEST = 20_000;

test("a second device reads 5,000 small changes within 20 s of syncing again", async () => {
  const { firstMs, lastMs, perSecond, errors } = await catchUp({
    browser,
    server,
    count: COUNT,
  });
  console.log(
    `first readable ${(firstMs / 1000).toFixed(1)} s, all readable ${(lastMs / 1000).toFixed(1)} s, ${perSecond.toFixed(0)} changes/s`,
  );
  assert.deepEqual(errors, []);
  assert.ok(
    lastMs <= LONGEST,
    `5,000 changes took ${(lastMs / 1000).toFixed(1)} s (${perSecond.toFixed(0)} changes/s)`,
  );
});
