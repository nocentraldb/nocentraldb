// NOC-716: a tab that opened with lock N, after a tab with an additive
// successor lock N+1 took the database over. RFC 0006 ("The browser") and
// RFC 0012 refuse a tab whose lock differs from the owner's with
// `modelRefused`, and "the other tabs send their reads and writes to it",
// the owner. This test runs the sequence of the ticket:
//
// 1. Tab A opens with lock N and owns the database; it is hidden and gives
//    the database up (NOC-332).
// 2. Tab B opens with lock N+1, an additive successor, or with lock N,
//    and owns it.
// 3. Tab A then reads and writes, still hidden or shown again.
//
// With lock N, B answers A's read and write. With lock N+1, B refuses them
// with `modelRefused` and runs neither. Before NOC-716 the calls waited,
// in all three engines, until B gave the database up: A never learnt that
// B owned it.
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
 * How tab A's read and write end: `{ ok }` with what each answered, or
 * `{ error, message }`. A call that does not settle within 10 seconds
 * ends as an error that says so.
 */
const readAndWrite = (page, space) =>
  page.evaluate(async (space) => {
    const settle = (what, call) =>
      Promise.race([
        call().then(
          (ok) => ({ ok }),
          (error) => ({ error: error.code, message: error.message }),
        ),
        new Promise((resolve) =>
          setTimeout(() => resolve({ error: `${what} did not settle` }), 10000),
        ),
      ]);
    const read = await settle("the read", async () => {
      const page = await window.db.find(
        window.model.tasks.indexes.byStatusPriority.equal("open"),
      );
      return page.items.map((task) => task.title).sort();
    });
    const write = await settle("the write", async () => {
      const project = await window.db.spaces.get(space);
      await project.create(window.model.tasks, {
        title: "from A after B took over",
        status: "open",
        priority: 3,
      });
      return "written";
    });
    return { read, write };
  }, space);

/** The titles of the open tasks, as `page` reads them. */
const titles = (page) =>
  page.evaluate(async () => {
    const page = await window.db.find(
      window.model.tasks.indexes.byStatusPriority.equal("open"),
    );
    return page.items.map((task) => task.title).sort();
  });

/** Tab A owned the database with lock N and gave it up; tab B opened it with lock N, or N+1 when `successor`, and wrote; A, shown again when `visible`, reads and writes. */
const sequence = async (successor, visible) => {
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
  const b = await tab(context, successor ? lockN1 : lockN, model(successor));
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
  const got = await readAndWrite(a.page, space);
  return { context, a, b, got };
};

for (const visible of [false, true]) {
  const how = visible ? "shown again" : "still hidden";

  test(`a tab that gave the database up reaches a new owner with its lock, ${how}`, async () => {
    const { context, a, b, got } = await sequence(false, visible);
    assert.deepEqual(got, {
      read: { ok: ["from A", "from B"] },
      write: { ok: "written" },
    });
    assert.deepEqual(await titles(b.page), [
      "from A",
      "from A after B took over",
      "from B",
    ]);
    assert.deepEqual(a.errors, []);
    assert.deepEqual(b.errors, []);
    await context.close();
  });

  test(`a tab with lock N is refused with modelRefused by a new owner with lock N+1, and its calls do not run, ${how}`, async () => {
    const { context, a, b, got } = await sequence(true, visible);
    const refused = {
      error: "modelRefused",
      message: "another tab has this database open with another lock",
    };
    assert.deepEqual(got, { read: refused, write: refused });
    assert.deepEqual(await titles(b.page), ["from A", "from B"]);
    assert.deepEqual(a.errors, []);
    assert.deepEqual(b.errors, []);
    await context.close();
  });
}
