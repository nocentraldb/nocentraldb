// NOC-716: a tab that opened with lock N, after a tab with an additive
// successor lock N+1 took the database over. RFC 0006 ("The browser") and
// RFC 0012 refuse a tab whose lock differs from the owner's with
// `modelRefused`; the owner compares a tab's lock when it serves the tab's
// `open`. This test runs the sequence of the ticket:
//
// 1. Tab A opens with lock N and owns the database; it is hidden and gives
//    the database up (NOC-332).
// 2. Tab B opens with lock N+1, an additive successor, and owns it.
// 3. Tab A then reads and writes.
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

/** Lock N: the test lock. */
const lockN = JSON.parse(readFileSync(LOCK, "utf8"));

/** Lock N+1: lock N one version on, with a text `note` on tasks, an additive successor. */
const lockN1 = (() => {
  const next = structuredClone(lockN);
  next.model.version += 1;
  next.collections.tasks.fields.note = {
    rule: 1,
    since: next.model.version,
    type: "ncdb/string",
  };
  return next;
})();

/** The tasks of the test lock as an app declares them; `note` adds the field lock N+1 has. */
const model = (note) => `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      ${note ? "note: nc.string()," : ""}
    },
    {
      indexes: {
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
      },
    },
  ),
})`;

/** A page of `context` with the database opened with `lock` and `MODEL` as `window.db`. */
const tab = async (context, lock, MODEL) => {
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  await page.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      window.model = new Function("nc", `return ${MODEL}`)(nc);
      window.db = await nc.open({ model: window.model, lock, name: "locks" });
    },
    { lock, MODEL },
  );
  return { page, errors };
};

/** Hides `page` as switching away from it does: its visibilityState reads "hidden", and visibilitychange fires. */
const hide = (page) =>
  page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });

/** Shows `page` again: its visibilityState reads "visible", and visibilitychange fires. */
const show = (page) =>
  page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });

/** Waits until no tab of `page`'s origin holds the database's Web Lock. */
const released = async (page) => {
  const start = Date.now();
  for (;;) {
    const held = await page.evaluate(async () =>
      (await navigator.locks.query()).held.map((lock) => lock.name),
    );
    if (!held.includes("nocentraldb/locks")) return;
    if (Date.now() - start > 15000) assert.fail(`still held: ${held}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
};

/**
 * How tab A's read and write end, each within `ms`: `{ ok }` with what it
 * answered, `{ error }` with its code, or `{ pending: true }` when it did
 * not settle in time.
 */
const readAndWrite = (page, space, ms) =>
  page.evaluate(
    async ({ space, ms }) => {
      window.calls = window.calls ?? [];
      const settle = (call) => {
        const p = call().then(
          (ok) => ({ ok }),
          (error) => ({
            error: error.code ?? String(error),
            message: error.message,
          }),
        );
        window.calls.push(p);
        return Promise.race([
          p.then(
            (ok) => ({ ok }),
            (error) => ({ error: error.code ?? String(error) }),
          ),
          new Promise((resolve) =>
            setTimeout(() => resolve({ pending: true }), ms),
          ),
        ]);
      };
      const read = await settle(async () => {
        const page = await window.db.find(
          window.model.tasks.indexes.byStatusPriority.equal("open"),
        );
        return page.items
          .map((task) => ({ title: task.title, note: task.note ?? null }))
          .sort((a, b) => a.title.localeCompare(b.title));
      });
      const write = await settle(async () => {
        const project = await window.db.spaces.get(space);
        await project.create(window.model.tasks, {
          title: "from A after B took over",
          status: "open",
          priority: 3,
        });
        return "written";
      });
      return { read, write };
    },
    { space, ms },
  );

for (const [lockOfB, successor] of [
  ["N", false],
  ["N+1", true],
])
  for (const visible of [false, true]) {
    test(`a tab with lock N after a tab with lock ${lockOfB} took over, ${visible ? "shown again" : "still hidden"}`, async () => {
      const context = await browser.newContext();
      const a = await tab(context, lockN, model(false));
      const space = await a.page.evaluate(async () => {
        const project = await window.db.spaces.create();
        await project.create(window.model.tasks, {
          title: "from A",
          status: "open",
          priority: 1,
        });
        return project.id;
      });
      await hide(a.page);
      await released(a.page);
      const b = await tab(
        context,
        successor ? lockN1 : lockN,
        model(successor),
      );
      await b.page.evaluate(
        async ({ space, successor }) => {
          const project = await window.db.spaces.get(space);
          await project.create(window.model.tasks, {
            title: "from B",
            status: "open",
            priority: 2,
            ...(successor ? { note: "a field lock N does not know" } : {}),
          });
        },
        { space, successor },
      );
      if (visible) await show(a.page);
      const got = await readAndWrite(a.page, space, 5000);
      console.log(JSON.stringify({ lockOfB, visible, got }));
      await hide(b.page);
      const later = await a.page.evaluate(() =>
        Promise.race([
          Promise.all(window.calls),
          new Promise((r) => setTimeout(() => r("still pending"), 10000)),
        ]),
      );
      const after = await readAndWrite(a.page, space, 5000);
      console.log(
        "AFTER B HID",
        JSON.stringify({ lockOfB, visible, later, after }),
      );
      assert.deepEqual(a.errors, []);
      assert.deepEqual(b.errors, []);
      await context.close();
    });
  }
