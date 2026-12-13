// NOC-881: a database whose keys the browser deleted, while its file on
// OPFS stayed, is refused, and no new key is drawn beside it. IndexedDB,
// which holds the member key (RFC 0003, "How the SDK hides keys"), can go
// while OPFS keeps the file: Safari's seven-day deletion names IndexedDB,
// and whether it reaches OPFS is unknown (RFC 0006, "What a browser does
// with the copy"). New keys beside the file would make the browser a new
// member over an older member's copy, so `nc.open` fails with
// `storageFailed`, as the Rust SDK's browser test
// `opfs_a_database_whose_keys_are_gone_does_not_open_and_draws_none`
// expects. The app can delete the database and open it again empty, under
// new keys: the person pairs the browser again as a new device.
//
// The test deletes IndexedDB itself, in two forms: only the database of
// the keys, and every IndexedDB database of the origin, which takes the
// SDK's record of the databases it opened (`nocentraldb-opened`, NOC-445)
// with it, so the open looks like a first one beside an existing file.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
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

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

const MODEL = `nc.model({
  tasks: nc.collection({ title: nc.string(), priority: nc.int() }),
})`;

/**
 * Opens, writes and closes the database `name`; deletes the IndexedDB
 * databases `doomed` picks; opens it twice, and reads the records its key
 * database holds after each; deletes it with `nc.deleteDatabase` and opens
 * it again.
 */
const keysGone = async (name, doomed) => {
  const page = await (await browser.newContext()).newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  const result = await page.evaluate(
    async ({ lock, MODEL, name, doomed }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const done = (request) =>
        new Promise((resolve, reject) => {
          request.onsuccess = () => resolve(request.result);
          request.onerror = () => reject(request.error);
        });
      // Each step gets a limit and a name, so a step that never settles
      // fails the test and says which one it was.
      // What the origin holds when a step did not settle: the Web Locks
      // held and waited for, the IndexedDB databases, and whether a delete
      // of the key database from the page is blocked by an open connection.
      const state = async () => {
        const locks = await navigator.locks.query();
        const names = (list) => (list ?? []).map((lock) => lock.name);
        const databases = (await indexedDB.databases()).map((db) => db.name);
        const probe = await new Promise((resolve) => {
          const request = indexedDB.deleteDatabase(`nocentraldb/${name}`);
          request.onblocked = () => resolve("blocked");
          request.onsuccess = () => resolve("deleted");
          request.onerror = () => resolve("failed");
          setTimeout(() => resolve("pending after 5 s"), 5_000);
        });
        return JSON.stringify({
          held: names(locks.held),
          pending: names(locks.pending),
          databases,
          probe,
        });
      };
      // Each step gets a limit and a name, so a step that never settles
      // fails the test and says which one it was, with the origin's state.
      const step = (label, promise) =>
        Promise.race([
          promise,
          new Promise((_, reject) =>
            setTimeout(async () => {
              const now = await state().catch((e) => String(e));
              reject(new Error(`${label} did not settle in 60 s: ${now}`));
            }, 60_000),
          ),
        ]);
      const keyDatabase = `nocentraldb/${name}`;
      // How many records the key database holds: none when it is gone.
      const keyRecords = async () => {
        const all = await indexedDB.databases();
        if (!all.some((db) => db.name === keyDatabase)) return 0;
        const db = await done(indexedDB.open(keyDatabase));
        try {
          if (!db.objectStoreNames.contains("keys")) return 0;
          return await done(
            db.transaction("keys", "readonly").objectStore("keys").count(),
          );
        } finally {
          db.close();
        }
      };
      const outcome = (promise) =>
        promise.then(
          async (db) => {
            const opened = {
              identity: db.account.identity,
              spaces: (await db.spaces.list()).length,
            };
            await db.close();
            return opened;
          },
          (e) => ({ code: e.code }),
        );
      const first = await nc.open({ model, lock, name });
      const identity = first.account.identity;
      const space = await first.spaces.create();
      await space.create(model.tasks, { title: "before", priority: 1 });
      await first.close();
      const before = await step("reading the keys first", keyRecords());
      const names =
        doomed === "keys"
          ? [keyDatabase]
          : (await indexedDB.databases()).map((db) => db.name);
      for (const each of names) {
        // The closed worker may still hold a connection; the delete waits.
        await step(`deleting ${each}`, done(indexedDB.deleteDatabase(each)));
      }
      const refused = await step(
        "the first open",
        outcome(nc.open({ model, lock, name })),
      );
      const drawn = await step("reading the keys", keyRecords());
      const again = await step(
        "the second open",
        outcome(nc.open({ model, lock, name })),
      );
      const drawnAgain = await step("reading the keys again", keyRecords());
      await step(
        "the delete",
        nc.deleteDatabase({ name, discardUnconfirmed: true }),
      );
      const fresh = await step(
        "the open after the delete",
        outcome(nc.open({ model, lock, name })),
      );
      return {
        before,
        refused,
        drawn,
        again,
        drawnAgain,
        fresh: { ...fresh, sameIdentity: fresh.identity === identity },
      };
    },
    { lock, MODEL, name, doomed },
  );
  assert.equal(result.before, 2, "the wrapping key and the key record");
  assert.deepEqual(result.refused, { code: "storageFailed" });
  assert.equal(result.drawn, 0, "the refused open drew no key");
  assert.deepEqual(result.again, { code: "storageFailed" });
  assert.equal(result.drawnAgain, 0, "the second refused open drew no key");
  assert.equal(result.fresh.spaces, 0);
  assert.equal(result.fresh.sameIdentity, false);
  assert.deepEqual(errors, []);
};

test("a database whose key database is gone while its file stays is refused with storageFailed, draws no key, and opens empty under new keys once deleted", {
  timeout: 240_000,
}, async () => {
  await keysGone("keyless", "keys");
});

test("a database whose origin lost all of IndexedDB while its file stays is refused with storageFailed, draws no key, and opens empty under new keys once deleted", {
  timeout: 240_000,
}, async () => {
  await keysGone("unrecorded", "all");
});
