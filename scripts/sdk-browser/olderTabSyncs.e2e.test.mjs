// NOC-1122: a tab with an older lock syncs and parks a field that only a
// newer lock has. Two devices of one account share a space through the
// local relay. On the phone, tab B opens the database with lock N+1,
// which adds `tasks.note`, pairs and gives the database up. Tab A, an
// older version of the app that stayed open across a deploy, takes it
// over with lock N and syncs. The laptop writes a task with a note: tab A
// folds it and parks the note, since lock N does not know it. Tab B then
// takes the database back with lock N+1 and must read the note.
//
// Natively, such a parked field stayed unset for every later open with
// the newer lock until NOC-1122 (sync/tests/parked_known.rs). This test
// shows what a browser does.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { startRelay } from "./relay.mjs";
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

/** A page of `context` on the SDK's page, with `model` as `window.model` and a wait. */
const page = async (context, MODEL) => {
  const tab = await context.newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.goto(`${server.url}/`);
  await tab.waitForFunction(() => window.ready === true);
  await tab.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
    /** Resolves to the first truthy result of `check`, polled every 50 ms, for at most 30 s. */
    window.until = async (what, check) => {
      const start = Date.now();
      for (;;) {
        const value = await check();
        if (value) return value;
        if (Date.now() - start > 30_000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    };
  }, MODEL);
  return { tab, errors };
};

/** Hides `tab` as switching away from it does: its visibilityState reads "hidden", and visibilitychange fires. */
const hide = (tab) =>
  tab.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => "hidden",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });

/** Waits until no tab of `tab`'s origin holds the Web Lock of the database `name`. */
const released = async (tab, name) => {
  const start = Date.now();
  for (;;) {
    const held = await tab.evaluate(async () =>
      (await navigator.locks.query()).held.map((lock) => lock.name),
    );
    if (!held.includes(`nocentraldb/${name}`)) return;
    if (Date.now() - start > 15000) assert.fail(`still held: ${held}`);
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
};

test("a newer tab reads a field an older tab parked while it synced", async () => {
  const laptopContext = await browser.newContext();
  const phoneContext = await browser.newContext();
  const laptop = await page(laptopContext, model(true));
  const invitation = await laptop.tab.evaluate(async (lock) => {
    const db = await nc.open({ model: window.model, lock, name: "laptop" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lockN1);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    // Tab B, the newer app, pairs the phone and holds the space.
    const b = await page(phoneContext, model(true));
    const asked = await b.tab.evaluate(
      async ({ lock, url }) => {
        window.db = await nc.open({
          model: window.model,
          lock,
          name: "phone",
          pairing: "request",
          relay: url,
        });
        return String(await window.db.invitation());
      },
      { lock: lockN1, url: relay.url },
    );
    const paired = await laptop.tab.evaluate(
      async ({ lock, url, asked }) => {
        window.db = await nc.open({
          model: window.model,
          lock,
          name: "laptop",
          relay: url,
        });
        window.space = await window.db.spaces.create();
        const { answer } = await window.db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return { answer: String(answer), space: window.space.id };
      },
      { lock: lockN1, url: relay.url, asked },
    );
    await b.tab.evaluate(async ({ answer, space }) => {
      await window.db.account.completePairing(nc.pairingAnswer(answer));
      await window.until("the phone holds the space", () =>
        window.db.spaces.get(space).catch(() => null),
      );
    }, paired);
    await hide(b.tab);
    await released(b.tab, "phone");

    // Tab A, the older app, takes the database over and syncs.
    const a = await page(phoneContext, model(false));
    await a.tab.evaluate(
      async ({ lock, url }) => {
        window.db = await nc.open({
          model: window.model,
          lock,
          name: "phone",
          relay: url,
        });
        await window.until(
          "the older lock's rebuild ends",
          () => window.db.view.current().rebuild === null,
        );
      },
      { lock: lockN, url: relay.url },
    );

    const id = await laptop.tab.evaluate(async () => {
      const { ids } = await window.space.create(window.model.tasks, {
        title: "from the laptop",
        status: "open",
        priority: 1,
        note: "a field lock N does not know",
      });
      return ids[0];
    });
    const parked = await a.tab.evaluate(
      async ({ space, id }) => {
        const project = await window.db.spaces.get(space);
        await window.until("tab A folds the task", () =>
          project.get(window.model.tasks, id),
        );
        return project.status.current().parked;
      },
      { space: paired.space, id },
    );
    assert.deepEqual(parked, { unknownField: 1 }, "tab A parks the note");
    await hide(a.tab);
    await released(a.tab, "phone");

    // Tab B takes the database back with the newer lock.
    await b.tab.reload();
    await b.tab.waitForFunction(() => window.ready === true);
    const note = await b.tab.evaluate(
      async ({ lock, MODEL, space, id }) => {
        window.model = new Function("nc", `return ${MODEL}`)(window.nc);
        window.db = await nc.open({ model: window.model, lock, name: "phone" });
        const project = await window.db.spaces.get(space);
        const task = await project.get(window.model.tasks, id);
        return {
          note: task?.note ?? null,
          parked: project.status.current().parked,
        };
      },
      { lock: lockN1, MODEL: model(true), space: paired.space, id },
    );
    assert.equal(note.note, "a field lock N does not know");
    assert.deepEqual(note.parked, {}, "nothing stays parked");
    assert.deepEqual(laptop.errors, []);
    assert.deepEqual(a.errors, []);
    assert.deepEqual(b.errors, []);
  } finally {
    relay.stop();
    await laptopContext.close();
    await phoneContext.close();
  }
});
