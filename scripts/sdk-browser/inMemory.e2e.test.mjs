// NOC-810: an app's tests open a throwaway database in memory in the
// browser, with `nc.open({ inMemory: true })`, as the Node.js SDK's
// `inMemory` does (RFC 0009, "Open and close"). It needs no OPFS: the test
// runs in each engine's private window (engine.mjs, `launchPrivate`), where
// Firefox and WebKit have none, and in Chromium, which has one there, it
// checks that nothing lands on it. Two such databases are open at once in
// one page, and they write, read and sync through the local relay like a
// database on OPFS.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launchPrivate } from "./engine.mjs";
import { startRelay } from "./relay.mjs";
import { startServer } from "./server.mjs";

let server;
let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
  else build();
  server = await startServer({ port: 0 });
  browser = await launchPrivate();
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

/** A private window's page with the package loaded, the model and a poll helper. */
const page = async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
    /** Polls `check` until it gives a value, for up to 20 seconds. */
    window.until = async (what, check) => {
      const start = Date.now();
      for (;;) {
        const got = await check().catch(() => undefined);
        if (got) return got;
        if (Date.now() - start > 20000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    };
    /** The names on this window's OPFS, or null where it has none. */
    window.opfsNames = async () => {
      try {
        const root = await navigator.storage.getDirectory();
        const names = [];
        for await (const name of root.keys()) names.push(name);
        return names;
      } catch {
        return null;
      }
    };
  }, MODEL);
  return { page: opened, errors };
};

test("a database in memory opens without OPFS, writes, reads and reports a temporary copy", async () => {
  const { page: opened, errors } = await page();
  const seen = await opened.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, inMemory: true });
    const space = await db.spaces.create();
    let id;
    await space.write((tx) => {
      id = tx.create(model.tasks, {
        title: "in memory",
        status: "open",
        priority: 2,
      });
    });
    const read = await space.get(model.tasks, id);
    const found = await db.find(
      model.tasks.indexes.byStatusPriority.equal("open"),
    );
    const storage = db.durability.current().storage;
    await db.close();
    return {
      title: read.title,
      found: found.items.map((task) => task.title),
      storage,
      opfs: await window.opfsNames(),
    };
  }, lock);
  assert.equal(seen.title, "in memory");
  assert.deepEqual(seen.found, ["in memory"]);
  assert.equal(seen.storage, "temporary");
  // Nothing on OPFS, where the window has one (Chromium's private window).
  assert.ok(seen.opfs === null || seen.opfs.length === 0, `${seen.opfs}`);
  assert.deepEqual(errors, []);
});

test("a database in memory takes no name", async () => {
  const { page: opened } = await page();
  const code = await opened.evaluate(async (lock) => {
    const { nc, model } = window;
    return nc.open({ model, lock, inMemory: true, name: "tests" }).then(
      () => "opened",
      (error) => error.code,
    );
  }, lock);
  assert.equal(code, "invalidValue");
});

test("two databases in memory are open at once, and one reads what the other wrote after sync through the relay", async () => {
  const { page: opened, errors } = await page();
  // The writer's account creates the space, so the relay must admit it:
  // its relay URL comes from a function that waits for the relay below.
  const invitation = await opened.evaluate(async (lock) => {
    const { nc, model } = window;
    let given;
    window.relayUrl = new Promise((resolve) => {
      given = resolve;
    });
    window.giveRelay = given;
    window.writer = await nc.open({
      model,
      lock,
      inMemory: true,
      relay: () => window.relayUrl,
    });
    return String(await window.writer.invitation());
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const seen = await opened.evaluate(
      async ({ lock, url }) => {
        const { nc, model, writer } = window;
        window.giveRelay(url);
        const reader = await nc.open({
          model,
          lock,
          inMemory: true,
          relay: url,
        });
        const space = await writer.spaces.create();
        let id;
        await space.write((tx) => {
          id = tx.create(model.tasks, {
            title: "synced",
            status: "open",
            priority: 1,
          });
        });
        const asked = nc.invitation(String(await reader.invitation()));
        const fingerprint = await space.members
          .add(asked, { role: "writer" })
          .catch((error) => error.fingerprint);
        await space.members.add(asked, { role: "writer", fingerprint });
        await window.until(
          "the relay confirmed the writer's changes",
          async () => writer.sync.current().unconfirmed === 0,
        );
        const title = await window.until(
          "the reader reads the task",
          async () => {
            const theirs = await reader.spaces.get(space.id);
            return (await theirs.get(model.tasks, id))?.title;
          },
        );
        const members = reader.member !== writer.member;
        await reader.close();
        await writer.close();
        return { title, members };
      },
      { lock, url: relay.url },
    );
    assert.equal(seen.title, "synced");
    assert.ok(seen.members, "two databases, two members");
    assert.deepEqual(errors, []);
  } finally {
    relay.stop();
  }
});
