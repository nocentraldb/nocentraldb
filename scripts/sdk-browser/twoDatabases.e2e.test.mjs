// One database of an origin on OPFS at a time (NOC-1032): the browser's
// pool of OPFS access handles covers the whole origin, and the worker of
// the database that is open holds it. A second database, in the same page
// or in another tab of the origin, fails with `storageFailed`, whose text
// names the database that is open and says to close it first; once that
// one is closed, the second opens. A database in memory needs no OPFS and
// opens beside it.
//
// It runs in the engine SDK_BROWSER_ENGINE names (engine.mjs).
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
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
      project: nc.link("projects"),
      customer: nc.ref("projects"),
      doneOn: nc.date(),
      dueAt: nc.timestamp(),
    },
    {
      indexes: {
        byPriority: nc.index(["priority"]),
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
        open: nc.index(["status", "priority"], { equal: 1, scope: "space" }),
        byDueAt: nc.index([{ field: "dueAt", direction: "desc" }]),
      },
    },
  ),
  projects: nc.collection({ name: nc.string() }),
})`;

/** A page of the test app, ready. */
const page = async (context) => {
  const tab = await context.newPage();
  await tab.goto(`${server.url}/`);
  await tab.waitForFunction(() => window.ready === true);
  return tab;
};

/** Opens the database `name` in `tab` as window.dbs[name]; "open", or the error's code and text. */
const open = (tab, name, options = {}) =>
  tab.evaluate(
    async ({ lock, MODEL, name, options }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      window.dbs ??= {};
      try {
        window.dbs[name ?? "memory"] = await nc.open({
          model,
          lock,
          ...(name === undefined ? { inMemory: true } : { name }),
          ...options,
        });
        return "open";
      } catch (error) {
        return { code: error.code, message: error.message };
      }
    },
    { lock, MODEL, name, options },
  );

const close = (tab, name) =>
  tab.evaluate((name) => window.dbs[name].close(), name);

test(`in ${engine}, a second database in the same page names the open one, and opens once it closed`, async () => {
  const tab = await page(await browser.newContext());
  assert.equal(await open(tab, "board"), "open");
  const second = await open(tab, "account", { pairing: "request" });
  assert.equal(second.code, "storageFailed");
  assert.match(second.message, /the database "board" of this origin is open/);
  assert.match(second.message, /close it first/);
  // A database in memory needs no OPFS.
  assert.equal(await open(tab, undefined), "open");
  await close(tab, "memory");
  await close(tab, "board");
  assert.equal(await open(tab, "account", { pairing: "request" }), "open");
  await close(tab, "account");
});

test(`in ${engine}, a database in another tab of the origin names the open one`, async () => {
  const context = await browser.newContext();
  const first = await page(context);
  const second = await page(context);
  assert.equal(await open(first, "board"), "open");
  const refused = await open(second, "account");
  assert.equal(refused.code, "storageFailed");
  assert.match(refused.message, /the database "board" of this origin is open/);
  await close(first, "board");
  assert.equal(await open(second, "account"), "open");
  await close(second, "account");
});
