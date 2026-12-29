// A cursor across a takeover (NOC-1076): a tab that takes the database
// over runs a new core, and the page keeps the cursors the old core gave.
// The new core numbered its cursors from the same start, so an old cursor
// named a cursor of the new core, and a page after it read on from another
// position of the same index, silently. Each core now starts at random,
// and the old cursor fails with cursorOfAnotherModel. Run as
// sdk.e2e.test.mjs is: by the task `repo:sdk-browser`, not by `pnpm gates`.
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

test(`in ${engine}, a cursor of the owner that closed reads no page in the next owner's core`, async () => {
  const context = await browser.newContext();
  const owner = await context.newPage();
  const other = await context.newPage();
  const errors = [];
  for (const tab of [owner, other]) {
    tab.on("pageerror", (error) => errors.push(error));
    await tab.goto(`${server.url}/`);
    await tab.waitForFunction(() => window.ready === true);
  }
  const open = ({ lock, MODEL }) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
    return window.nc
      .open({ model: window.model, lock, name: "cursor" })
      .then((db) => {
        window.db = db;
      });
  };
  try {
    await owner.evaluate(open, { lock, MODEL });
    await owner.evaluate(async () => {
      const space = await window.db.spaces.create();
      for (let priority = 0; priority < 30; priority++) {
        await space.create(window.model.tasks, {
          title: `task ${priority}`,
          status: "open",
          priority,
        });
      }
    });
    await other.evaluate(open, { lock, MODEL });
    const first = await other.evaluate(async () => {
      window.first = await window.db.find(
        window.model.tasks.indexes.byPriority.take(10),
      );
      return window.first.items.map((task) => task.priority);
    });
    assert.deepEqual(first, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
    // The owner closes, and the other tab takes the database over.
    await owner.evaluate(() => window.db.close());
    const result = await other.evaluate(async () => {
      const byPriority = window.model.tasks.indexes.byPriority;
      // The new core gives a page of the same index, with a cursor.
      const fresh = await window.db.find(byPriority.take(2));
      const after = await window.db
        .find(byPriority.take(10).after(window.first.cursor))
        .then(
          (page) => page.items.map((task) => task.priority),
          (error) => error.code,
        );
      return { fresh: fresh.items.map((task) => task.priority), after };
    });
    assert.deepEqual(result, { fresh: [0, 1], after: "cursorOfAnotherModel" });
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
  }
});
