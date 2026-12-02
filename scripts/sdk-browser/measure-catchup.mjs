// Measures how fast a second device catches up on another device's
// changes (NOC-755), with catchUp.mjs: for each count, the time from the
// second device's resume to its first and last readable change, and the
// changes per second. Each count runs in fresh windows with a fresh relay.
//
//   node scripts/sdk-browser/build.mjs
//   node scripts/sdk-browser/measure-catchup.mjs --counts 500,5000
//
// SDK_BROWSER_ENGINE names the engine, as for the e2e files. Not a test.
import { parseArgs } from "node:util";
import { catchUp } from "./catchUp.mjs";
import { engine, launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

const { values } = parseArgs({
  options: { counts: { type: "string", default: "500,5000" } },
});
const counts = values.counts.split(",").map(Number);
for (const n of counts) {
  if (!Number.isInteger(n) || n <= 0) {
    throw new Error("--counts takes positive integers, separated by commas");
  }
}

const server = await startServer({ port: 0 });
const browser = await launch();
try {
  for (const count of counts) {
    const { firstMs, lastMs, perSecond, errors } = await catchUp({
      browser,
      server,
      count,
    });
    console.log(
      `${engine}, ${count} changes: first readable ${(firstMs / 1000).toFixed(1)} s, ` +
        `all readable ${(lastMs / 1000).toFixed(1)} s, ${perSecond.toFixed(0)} changes/s`,
    );
    for (const error of errors) console.log(`page error: ${error}`);
  }
} finally {
  await browser.close();
  await server.close();
}
