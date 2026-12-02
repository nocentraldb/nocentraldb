// Measures how fast a second device catches up on another device's
// changes (NOC-755). By default, with catchUp.mjs: for each count, the
// time from the second device's resume to its first and last readable
// change, and the changes per second. With --rich-text, with
// catchUpRichText.mjs: the consumer's case, a reopen after rich-text edits
// to --notes notes, --rounds each, timed until the open resolves, the
// spaces are folded and every binding shows its edits. Each run uses fresh
// windows and a fresh relay.
//
//   node scripts/sdk-browser/build.mjs
//   node scripts/sdk-browser/measure-catchup.mjs --counts 500,5000
//   node scripts/sdk-browser/measure-catchup.mjs --rich-text --notes 50 --rounds 9
//
// SDK_BROWSER_ENGINE names the engine, as for the e2e files. Not a test.
import { parseArgs } from "node:util";
import { catchUp } from "./catchUp.mjs";
import { catchUpRichText } from "./catchUpRichText.mjs";
import { engine, launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

const { values } = parseArgs({
  options: {
    counts: { type: "string", default: "500,5000" },
    "rich-text": { type: "boolean", default: false },
    notes: { type: "string", default: "50" },
    rounds: { type: "string", default: "9" },
  },
});
const counts = values.counts.split(",").map(Number);
const notes = Number(values.notes);
const rounds = Number(values.rounds);
for (const n of [...counts, notes, rounds]) {
  if (!Number.isInteger(n) || n <= 0) {
    throw new Error("--counts, --notes and --rounds take positive integers");
  }
}

const seconds = (ms) => `${(ms / 1000).toFixed(1)} s`;

const server = await startServer({ port: 0 });
const browser = await launch();
try {
  if (values["rich-text"]) {
    const { openMs, foldedMs, boundMs, changes, errors } =
      await catchUpRichText({ browser, server, notes, rounds });
    console.log(
      `${engine}, ${notes} notes, ${rounds} rich-text edits each (${changes} changes), after a reopen:`,
    );
    console.log(`open resolved:         ${seconds(openMs)}`);
    console.log(`spaces folded to head: ${seconds(foldedMs)}`);
    console.log(`every binding shows:   ${seconds(boundMs)}`);
    for (const error of errors) console.log(`page error: ${error}`);
  } else {
    for (const count of counts) {
      const { firstMs, lastMs, perSecond, errors } = await catchUp({
        browser,
        server,
        count,
      });
      console.log(
        `${engine}, ${count} changes: first readable ${seconds(firstMs)}, ` +
          `all readable ${seconds(lastMs)}, ${perSecond.toFixed(0)} changes/s`,
      );
      for (const error of errors) console.log(`page error: ${error}`);
    }
  }
} finally {
  await browser.close();
  await server.close();
}
