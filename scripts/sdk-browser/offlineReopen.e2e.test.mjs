// NOC-698: a page that is already loaded reopens its database without
// network. Each `nc.open` started a new Worker, and WebKit does not take
// the worker's script from its cache when offline, even within the same
// page, so the reopen failed after about 56 ms. Now the page keeps the
// worker a closed database gave back and the next open runs in it.
//
// The test opens a database, writes, closes it, then cuts the network in
// two ways: the browser context goes offline, and the server that served
// the page and the package stops, so no engine can fetch anything again,
// cache or not (the server sends `no-store`). The open after that must
// succeed and read what was written. A first open on a cold page with no
// network is out of scope: it needs the app's own offline shell.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
  else build();
  browser = await launch();
});

after(async () => {
  await browser?.close();
});

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

const MODEL = `nc.model({
  tasks: nc.collection({ title: nc.string(), priority: nc.int() }),
})`;

/** A loaded page of a new context, served by a server of its own, which `cut` stops. */
const loaded = async () => {
  const server = await startServer({ port: 0 });
  const context = await browser.newContext();
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  const cut = async () => {
    await context.setOffline(true);
    await server.close();
  };
  return { page, errors, cut, close: () => context.close() };
};

/** The outcome of an open of `name` in `page`: the title of the task `written` names, or the error. */
const reopen = (page, name, written) =>
  page.evaluate(
    async ({ lock, name, written }) => {
      const { nc, model } = window;
      try {
        const db = await nc.open({ model, lock, name });
        try {
          const space = await db.spaces.get(written.space);
          const task = await space.get(model.tasks, written.task);
          return { title: task?.title };
        } finally {
          await db.close();
        }
      } catch (error) {
        return { error: `${error.code}: ${error.message}` };
      }
    },
    { lock, name, written },
  );

test("a loaded page closes its database, loses the network and opens it again", async () => {
  const { page, errors, cut, close } = await loaded();
  const written = await page.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      window.model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model: window.model, lock, name: "offline" });
      const space = await db.spaces.create();
      const { ids } = await space.create(window.model.tasks, {
        title: "kept",
        priority: 1,
      });
      await db.close();
      return { space: space.id, task: ids[0] };
    },
    { lock, MODEL },
  );
  await cut();
  assert.deepEqual(await reopen(page, "offline", written), { title: "kept" });
  // A second close and open, still offline, reuses the worker again.
  assert.deepEqual(await reopen(page, "offline", written), { title: "kept" });
  assert.deepEqual(errors, []);
  await close();
});
