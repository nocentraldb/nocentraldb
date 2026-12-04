// NOC-531: nc.deleteDatabase deletes a closed database with its keys, in
// every engine. A database that never reached a relay goes with whatever
// it holds, as a failed import needs: the next open starts a new database
// with new keys. One that a tab of the origin owns, this one or another,
// is refused with `invalidValue`, and stays as it was. The relay rule
// (changes no relay confirmed) runs in Chromium in the Rust SDK's browser
// tests (crates/nocentraldb/src/browser/delete_tests.rs).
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

/** The test lock's tasks, as an app declares them. */
const MODEL = `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      urgent: nc.boolean(),
      tags: nc.set(nc.string()),
    },
    {
      indexes: {
        byPriority: nc.index(["priority"]),
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
        open: nc.index(["status", "priority"], { equal: 1, scope: "space" }),
      },
    },
  ),
})`;

/** A page of `context`, with the SDK loaded and the model built. */
const tab = async (context) => {
  const page = await context.newPage();
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  await page.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
  }, MODEL);
  return page;
};

/** Opens the database `name` in `page`; answers its account's identity and how many spaces it lists. */
const open = (page, name) =>
  page.evaluate(
    async ({ lock, name }) => {
      window.db = await window.nc.open({ model: window.model, lock, name });
      return {
        identity: window.db.account.identity,
        spaces: (await window.db.spaces.list()).length,
      };
    },
    { lock, name },
  );

/** Writes a space with a task into the open database of `page`. */
const write = (page) =>
  page.evaluate(async () => {
    const space = await window.db.spaces.create();
    await space.create(window.model.tasks, {
      title: "Imported",
      status: "open",
      priority: 1,
    });
  });

/** Deletes the database `name` from `page`: `"deleted"` or the error's code. */
const remove = (page, name) =>
  page.evaluate(async (name) => {
    try {
      await window.nc.deleteDatabase({ name });
      return "deleted";
    } catch (error) {
      return error.code ?? String(error);
    }
  }, name);

test("a closed database that never reached a relay is deleted, and the next open starts a new one", async () => {
  const context = await browser.newContext();
  try {
    const page = await tab(context);
    const first = await open(page, "imported");
    await write(page);
    await page.evaluate(() => window.db.close());

    assert.equal(await remove(page, "imported"), "deleted");

    const again = await open(page, "imported");
    assert.equal(again.spaces, 0, "nothing of the deleted database is left");
    assert.notEqual(again.identity, first.identity, "new keys, a new account");
  } finally {
    await context.close();
  }
});

test("a database this tab has open is refused and kept", async () => {
  const context = await browser.newContext();
  try {
    const page = await tab(context);
    const first = await open(page, "kept");
    await write(page);

    assert.equal(await remove(page, "kept"), "invalidValue");

    await page.evaluate(() => window.db.close());
    const again = await open(page, "kept");
    assert.equal(again.identity, first.identity, "the same keys");
    assert.equal(again.spaces, 1, "the same data");
  } finally {
    await context.close();
  }
});

test("a database another tab owns is refused until that tab closes it", async () => {
  const context = await browser.newContext();
  try {
    const owner = await tab(context);
    await open(owner, "shared");
    const other = await tab(context);

    assert.equal(await remove(other, "shared"), "invalidValue");

    await owner.evaluate(() => window.db.close());
    assert.equal(await remove(other, "shared"), "deleted");
  } finally {
    await context.close();
  }
});

test("a database that does not exist resolves", async () => {
  const context = await browser.newContext();
  try {
    const page = await tab(context);
    assert.equal(await remove(page, "never-opened"), "deleted");
  } finally {
    await context.close();
  }
});
