// Erasing one person after another in one space, in the browser
// (NOC-742): on one database of one account, without a relay, a space
// whose members all belong to the account takes provisional erasures (RFC
// 0008, "A provisional erasure in a space with one account"). Under Vitest
// browser mode, on 0.2.0-beta.2, the first `db.erase` took about 40 ms,
// the second, in a space that already held the first's provisional shred,
// 2 to 24 s, and the third never returned.
//
// The test does what that reproduction does: it writes three people
// into one space, then erases each in turn, every step awaited (read the
// person, `db.erasureRequest`, `db.account.signOff`, `db.erase`), with and
// without persistent storage requested. The model is the reproduction's,
// eraseAgain/model.ts, with its lock beside it. Every erasure must return
// within a bound far above what an erasure costs and far below the
// seconds the bug cost; a slow erasure under load is measured once more,
// on a fourth person, before the test fails, as writeCost does (NOC-705).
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
    join(ROOT, "scripts", "sdk-browser", "eraseAgain", "model.lock.json"),
    "utf8",
  ),
);

/** eraseAgain/model.ts, as the reproduction declares it. */
const MODEL = `nc.model({
  people: nc.collection(
    {
      name: nc.string().personal({ person: "self" }),
      archived: nc.boolean(),
    },
    { indexes: { byName: nc.index(["archived", "name"]) } },
  ),
})`;

/** The longest one erasure may take, in milliseconds: an erasure costs well under a second, the bug cost seconds and then hung. */
const BOUND = 3000;

/** How long the page waits for one erasure before it gives up on it, in milliseconds, so that a hang fails the test instead of its timeout. */
const GIVE_UP = 20000;

for (const persistentStorage of [undefined, "on-request"]) {
  test(`three people erased in turn in one space each take no longer than a bound (persistentStorage: ${persistentStorage ?? "unset"})`, async () => {
    const opened = await (await browser.newContext()).newPage();
    const errors = [];
    opened.on("pageerror", (error) => errors.push(error));
    await opened.goto(`${server.url}/`);
    await opened.waitForFunction(() => window.ready === true);
    const result = await opened.evaluate(
      async ({ lock, MODEL, BOUND, GIVE_UP, persistentStorage }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const db = await nc.open({
          model,
          lock,
          name: "alone",
          ...(persistentStorage ? { persistentStorage } : {}),
        });
        const space = await db.spaces.create();
        const ids = [];
        for (const name of ["Anna", "Ben", "Clara", "David"]) {
          const { ids: created } = await space.create(model.people, {
            name,
            archived: false,
          });
          ids.push(created[0]);
        }
        /** Erases the person `id` with the database's own sign-off: whether it was provisional, and how long `db.erase` took, or `null` when it did not return in time. */
        const eraseOne = async (id) => {
          const read = await space.get(model.people, id);
          const request = await db.erasureRequest(read);
          const { signOffs } = await db.account.signOff(request);
          const started = performance.now();
          const erased = await Promise.race([
            db.erase(request, signOffs),
            new Promise((resolve) => setTimeout(resolve, GIVE_UP, null)),
          ]);
          if (erased === null) return { provisional: null, took: null };
          const took = performance.now() - started;
          return { provisional: erased.shreds[0].provisional, took };
        };
        const erasures = [];
        for (const id of ids.slice(0, 3)) {
          const erasure = await eraseOne(id);
          erasures.push(erasure);
          if (erasure.took === null) break;
        }
        // A slow erasure under load is measured once more before it fails.
        const slow = erasures.some(
          (erasure) => erasure.took !== null && erasure.took > BOUND,
        );
        const again = slow ? await eraseOne(ids[3]) : undefined;
        return { erasures, again };
      },
      { lock, MODEL, BOUND, GIVE_UP, persistentStorage },
    );
    const ms = (took) => (took === null ? "never" : `${Math.round(took)} ms`);
    console.log(
      `db.erase: ${result.erasures.map((erasure) => ms(erasure.took)).join(", ")}${result.again ? `, again ${ms(result.again.took)}` : ""}`,
    );
    assert.equal(result.erasures.length, 3, "every erasure returned");
    for (const erasure of result.erasures) {
      assert.notEqual(erasure.took, null, "every erasure returned");
      assert.equal(erasure.provisional, true);
    }
    if (result.again !== undefined) {
      assert.ok(
        result.again.took !== null && result.again.took <= BOUND,
        `erasures took ${result.erasures.map((erasure) => ms(erasure.took)).join(", ")}, and once more ${ms(result.again.took)}, over ${BOUND} ms`,
      );
    }
    assert.deepEqual(errors, []);
  });
}
