// A second erasure next to a provisional one, in the browser (NOC-742): on
// one database of one account, without a relay, a space whose members all
// belong to the account takes provisional erasures (RFC 0008, "A
// provisional erasure in a space with one account"). A customer measured
// the first `db.erase` at 120–290 ms and the second, in a space that
// already held the first's provisional shred, at about 15.6 s.
//
// The test erases one person, then a second in the same space, and bounds
// how long the second `db.erase` takes. The bound is far above the cost of
// an erasure and far below the 15 s the bug cost, and a slow call under
// load is measured once more, on a third person, before the test fails,
// as writeCost does (NOC-705).
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, in each
// engine.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { build, prebuilt, ROOT } from "./build.mjs";
import { launch } from "./engine.mjs";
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
    join(ROOT, "scripts", "sdk-browser", "erase", "model.lock.json"),
    "utf8",
  ),
);

/** erase/model.ts, as an app declares it. */
const MODEL = `nc.model({
  people: nc.collection({ name: nc.string().personal({ person: "self" }) }),
})`;

/** The longest a second erasure may take, in milliseconds: an erasure costs well under a second, the bug cost about 15 s. */
const BOUND = 3000;

test("a second erasure in a space with a provisional one takes no longer than a bound", async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  const result = await opened.evaluate(
    async ({ lock, MODEL, BOUND }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "alone" });
      const space = await db.spaces.create();
      /** Writes a person and erases them with the database's own sign-off: whether it was provisional, and how long `db.erase` took. */
      const eraseOne = async (name) => {
        const { ids } = await space.create(model.people, { name });
        const read = await space.get(model.people, ids[0]);
        const request = await db.erasureRequest(read);
        const { signOffs } = await db.account.signOff(request);
        const started = performance.now();
        const erased = await db.erase(request, signOffs);
        const took = performance.now() - started;
        return { provisional: erased.shreds[0].provisional, took };
      };
      const first = await eraseOne("Anna Schmidt");
      const second = await eraseOne("Ben Weber");
      // A slow call under load is measured once more before it fails.
      const again =
        second.took > BOUND ? await eraseOne("Clara Hoffmann") : second;
      const pending = (await space.erasures.list()).filter(
        (erasure) => erasure.state === "provisional",
      ).length;
      await db.close();
      return { first, second, again, pending };
    },
    { lock, MODEL, BOUND },
  );
  console.log(
    `db.erase: first ${Math.round(result.first.took)} ms, second ${Math.round(result.second.took)} ms, again ${Math.round(result.again.took)} ms`,
  );
  assert.equal(result.first.provisional, true);
  assert.equal(result.second.provisional, true);
  assert.ok(
    result.again.took <= BOUND,
    `a second erasure took ${Math.round(result.second.took)} ms, and once more ${Math.round(result.again.took)} ms, over ${BOUND} ms`,
  );
  assert.ok(result.pending >= 2, "both erasures stay provisional");
  assert.deepEqual(errors, []);
});
