// NOC-719: a tab that takes the database over with an older lock. Tab B
// owns the database with lock N+1, which adds `tasks.note`, writes a task
// with a note, and gives the database up. Tab A then opens it with the
// older lock N, which RFC 0005 accepts "as an old client": what it does
// not know stays in the database as parked data, and "an old client
// cannot read, query or index data in fields it does not know" (RFC 0005,
// "Two checks: at build and on the device"; "Data from a newer model").
// So A's reads give no `note`.
//
// Before NOC-719, A's first read returned B's `note` in Chromium, Firefox
// and WebKit: the view folded by lock N+1 rebuilds by lock N in the
// background (NOC-156), and until then the SDK read it by the view's
// model, N+1, not by the app's lock. In the browser that rebuild does not
// run yet, so the tab kept reading `note`.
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
      window.db = await nc.open({ model: window.model, lock, name: "older" });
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

/** Waits until no tab of `page`'s origin holds the database's Web Lock. */
const released = async (page) => {
  const start = Date.now();
  for (;;) {
    const held = await page.evaluate(async () =>
      (await navigator.locks.query()).held.map((lock) => lock.name),
    );
    if (!held.includes("nocentraldb/older")) return;
    if (Date.now() - start > 15000) assert.fail(`still held: ${held}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
};

test("a tab that takes the database over with an older lock reads no field its lock does not know", async () => {
  const context = await browser.newContext();
  const b = await tab(context, lockN1, model(true));
  const { space, id } = await b.page.evaluate(async () => {
    const project = await window.db.spaces.create();
    const { ids } = await project.create(window.model.tasks, {
      title: "from B",
      status: "open",
      priority: 2,
      note: "a field lock N does not know",
    });
    return { space: project.id, id: ids[0] };
  });
  await hide(b.page);
  await released(b.page);

  const a = await tab(context, lockN, model(false));
  const read = await a.page.evaluate(
    async ({ space, id }) => {
      const found = await window.db.find(
        window.model.tasks.indexes.byStatusPriority.equal("open"),
      );
      const project = await window.db.spaces.get(space);
      const got = await project.get(window.model.tasks, id);
      // The fields of a task, without the `$` names the SDK adds.
      const fields = (task) =>
        Object.fromEntries(
          Object.entries(task).filter(([name]) => !name.startsWith("$")),
        );
      return { found: found.items.map(fields), got: got && fields(got) };
    },
    { space, id },
  );

  // Every field of lock N, unset ones as null, and no `note`.
  const task = {
    customer: null,
    doneOn: null,
    dueAt: null,
    estimate: null,
    priority: 2,
    project: null,
    status: "open",
    tags: null,
    title: "from B",
    urgent: null,
  };
  assert.deepEqual(read.found, [task]);
  assert.deepEqual(read.got, task);
  assert.deepEqual(a.errors, []);
  assert.deepEqual(b.errors, []);
  await context.close();
});
