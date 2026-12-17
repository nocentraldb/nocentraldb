// The Rust SDK's browser database, from an app's own crate (NOC-891; RFC
// 0009, "The Rust SDK"): the example opens its database on OPFS with
// `OpenOptions::browser`, so a reload opens the same database and the same
// member. The Rust SDK has no tab handover, so a second tab of the origin
// cannot open while the first tab's worker holds the SDK's storage, and
// fails with `StorageFailed`; the worker gives the storage back when its
// last database is dropped, and after a delete. `delete_browser_database` deletes a closed
// database with its keys, and refuses an open one. A database whose files
// the browser dropped while IndexedDB kept its keys fails with
// `StorageLost`.
//
// Runs as browser.e2e.mjs does: the task `tasks-rust-browser:browser` and
// the workflow browser-view.yml, in the engine SDK_BROWSER_ENGINE names.
import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { engine, launch } from "../../../scripts/sdk-browser/engine.mjs";
import { build, prebuilt } from "../build.mjs";
import { startServer } from "../server.mjs";

/** How long the page may take to start its worker. */
const WAIT = 30_000;

let server;
let browser;

before(async () => {
  prebuilt() ?? build();
  server = await startServer({ port: 0 });
  browser = await launch();
});

after(async () => {
  await browser?.close();
  await server?.close();
});

/** The example in a new tab of `context`; `call` runs a call in its worker. */
const tab = async (context) => {
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  const ready = async () => {
    await page.waitForSelector("body[data-ready='true']", { timeout: WAIT });
  };
  await page.goto(server.url);
  await ready();
  const call = (method, ...args) =>
    page.evaluate(({ method, args }) => window.tasks(method, ...args), {
      method,
      args,
    });
  const reload = async () => {
    await page.reload();
    await ready();
  };
  return { page, call, reload, errors };
};

/**
 * The message the worker's call behind `promise` rejected with, which
 * starts with the SDK's error code; fails when it resolves.
 */
const rejection = async (promise) => {
  try {
    await promise;
  } catch (error) {
    // Chromium and WebKit write "page.evaluate: Error: ", Firefox
    // "page.evaluate: ".
    return error.message.replace(/^page\.evaluate: (Error: )?/, "");
  }
  assert.fail("the call resolved");
};

test(`a reload opens the same database and the same member in ${engine}`, async () => {
  const context = await browser.newContext();
  const first = await tab(context);
  await first.call("open", null, false);
  const identity = await first.call("identity");
  const space = await first.call("createSpace");
  await first.call("addTask", space, "water the plants");

  await first.reload();
  await first.call("open", null, false);
  assert.equal(await first.call("identity"), identity);
  assert.deepEqual(await first.call("openTitles"), ["water the plants"]);
  assert.deepEqual(first.errors, []);
  await context.close();
});

test(`a second tab of the origin fails with StorageFailed while the first holds the storage in ${engine}`, async () => {
  const context = await browser.newContext();
  const first = await tab(context);
  await first.call("open", null, false);

  const second = await tab(context);
  const refused = await rejection(second.call("open", null, false));
  assert.match(refused, /^StorageFailed/);
  assert.deepEqual(first.errors, []);
  await context.close();
});

test(`a second tab opens once the first dropped its database, and after a delete, in ${engine}`, async () => {
  const context = await browser.newContext();
  const first = await tab(context);
  await first.call("open", null, false);
  const identity = await first.call("identity");
  await first.call("close");

  const second = await tab(context);
  await second.call("open", null, false);
  assert.equal(await second.call("identity"), identity);
  await second.call("close");

  await first.call("deleteDatabase", false);
  await second.call("open", null, false);
  assert.notEqual(await second.call("identity"), identity);
  assert.deepEqual(first.errors, []);
  assert.deepEqual(second.errors, []);
  await context.close();
});

test(`a closed database is deleted with its keys, and an open one is refused, in ${engine}`, async () => {
  const context = await browser.newContext();
  const first = await tab(context);
  await first.call("open", null, false);
  const identity = await first.call("identity");
  const space = await first.call("createSpace");
  await first.call("addTask", space, "water the plants");

  const refused = await rejection(first.call("deleteDatabase", false));
  assert.match(refused, /^InvalidValue/);

  await first.call("close");
  await first.call("deleteDatabase", false);
  await first.call("open", null, false);
  assert.notEqual(await first.call("identity"), identity);
  assert.deepEqual(await first.call("openTitles"), []);
  assert.deepEqual(first.errors, []);
  await context.close();
});

test(`a database whose files the browser dropped fails with StorageLost in ${engine}`, async () => {
  const context = await browser.newContext();
  const first = await tab(context);
  await first.call("open", null, false);
  await first.call("createSpace");

  // The reload ends the worker, which gives the storage up; the page then
  // drops the SDK's files on OPFS, and IndexedDB keeps the keys.
  await first.reload();
  await first.page.evaluate(async () => {
    const root = await navigator.storage.getDirectory();
    await root.removeEntry(".opfs-sahpool", { recursive: true });
  });
  const refused = await rejection(first.call("open", null, false));
  assert.match(refused, /^StorageLost/);
  assert.deepEqual(first.errors, []);
  await context.close();
});
