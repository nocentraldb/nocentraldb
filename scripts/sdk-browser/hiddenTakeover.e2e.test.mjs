// A hidden tab that calls the database (NOC-1063). The owner gives the
// database up when its page is hidden (NOC-332), so each call a hidden
// tab makes takes it over: a core opened again in a worker, and before
// this fix a connection to the relay that the tab cut, often before its
// hello, once the call was answered. A takeover also read the
// subscriptions again and called their listeners with what they already
// had: a live query, a space's status, the space list. A listener that
// reads the database took it over again, and so on, about once a second
// against a real relay.
//
// The test: one tab, syncing through a proxy that counts the connections
// it leads to the relay, with a live query of more than one page, a
// space's status and the space list, each with a listener that reads, as
// an app's views do. The page is hidden, makes one call, and must
// settle: a bounded number of takeovers, no new connection, and no
// further call of a listener. Shown again, it connects at once.
//
// How the page is hidden: its visibilityState reads "hidden" and a
// visibilitychange event fires, as frozen.e2e.test.mjs does, since
// Playwright cannot hide a page itself.
//
// Hiding the page changes the space's status by itself: the tab gives the
// database up, and with it the connection, so the status listener is
// called with `initialSyncComplete: false`, and that view reads once more.
// That call is part of the hide, not of the hidden tab's work, so the test
// waits for it before it starts to count (NOC-1108). On a slow runner it
// came later than the fixed 500 ms the test waited before, and was counted
// as a listener call while hidden.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { engine, launch } from "./engine.mjs";
import { startProxy } from "./peer.mjs";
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

/** Sets what `page`'s visibilityState reads, and fires visibilitychange, as switching away from it and back does. */
const visibility = (page, state) =>
  page.evaluate((state) => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => state,
    });
    document.dispatchEvent(new Event("visibilitychange"));
  }, state);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Waits until `check` holds, polling, at most `within` ms. */
const eventually = async (check, what, within = 15000) => {
  const start = Date.now();
  for (;;) {
    const got = await check();
    if (got === true) return;
    if (Date.now() - start > within) assert.fail(`${what}: ${got}`);
    await sleep(50);
  }
};

test(`a hidden ${engine} tab whose listeners read settles after one call, and connects at once when shown`, async () => {
  const relay = await startRelay();
  const proxy = await startProxy();
  proxy.lead(relay.url);
  const context = await browser.newContext();
  const tab = await context.newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  try {
    await tab.goto(`${server.url}/`);
    await tab.waitForFunction(() => window.ready === true);
    await tab.evaluate(
      async ({ lock, MODEL, url }) => {
        const { nc } = window;
        window.model = new Function("nc", `return ${MODEL}`)(nc);
        window.db = await nc.open({
          model: window.model,
          lock,
          name: "hidden",
          relay: url,
        });
        const project = await window.db.spaces.create();
        for (let priority = 0; priority < 30; priority++) {
          await project.create(window.model.tasks, {
            title: `task ${priority}`,
            status: "open",
            priority,
          });
        }
        // Each takeover opens the database in a core again, and says so
        // to the other tabs: the test counts these from beside them.
        window.takeovers = 0;
        // Whether a takeover holds the database now: "owner" until its tab
        // says it is "gone".
        window.held = false;
        new BroadcastChannel("nocentraldb/hidden").onmessage = (message) => {
          if (message.data?.kind === "owner") {
            window.takeovers += 1;
            window.held = true;
          }
          if (message.data?.kind === "gone") window.held = false;
        };
        // An app's views: each one reads the database again whenever its
        // subscription calls it, as a live query's wrapper does.
        window.reads = 0;
        window.pending = 0;
        const reads = () => {
          window.reads += 1;
          window.pending += 1;
          void window.db.spaces
            .list()
            .then(() =>
              window.db.find(
                window.model.tasks.indexes.byStatusPriority.equal("open"),
              ),
            )
            .catch(() => {})
            .finally(() => {
              window.pending -= 1;
            });
        };
        // A page of 10 of 30 tasks: it has a cursor.
        window.db.subscribe(
          window.model.tasks.indexes.byPriority.take(10),
          reads,
        );
        project.status.subscribe(reads);
        window.db.spaces.subscribe(reads);
        // Resolves once the status says the tab no longer syncs, as hiding
        // the page makes it: after every listener of that change ran.
        window.gaveUp = new Promise((resolve) => {
          project.status.subscribe((status) => {
            if (window.hiding && status.initialSyncComplete === false) {
              setTimeout(resolve, 0);
            }
          });
        });
      },
      { lock, MODEL, url: proxy.url },
    );
    await eventually(
      () =>
        tab.evaluate(
          () =>
            window.db.sync.current().connection === "connected" ||
            window.db.sync.current().connection,
        ),
      "the visible tab connects",
    );
    assert.equal(proxy.connections(), 1, "a visible tab holds one connection");

    await tab.evaluate(() => {
      window.hiding = true;
    });
    await visibility(tab, "hidden");
    const gaveUp = await tab.evaluate(() =>
      Promise.race([
        window.gaveUp.then(() => true),
        new Promise((resolve) => setTimeout(() => resolve(false), 10000)),
      ]),
    );
    assert.ok(
      gaveUp,
      "the hidden tab gave the database up: its status said so within 10 s",
    );
    // The view that status call woke reads once, which takes the database
    // over; the hide is over once that read ended and the tab gave the
    // database up again.
    await eventually(
      () =>
        tab.evaluate(
          () =>
            (window.pending === 0 && !window.held) ||
            `${window.pending} reads pending, held: ${window.held}`,
        ),
      "the reads the hide woke ended, and the hidden tab gave the database up again",
      10000,
    );
    const before = {
      takeovers: await tab.evaluate(() => window.takeovers),
      reads: await tab.evaluate(() => window.reads),
      connections: proxy.connections(),
    };
    // One call, as an app's timer makes.
    await tab.evaluate(() => window.db.spaces.list());
    await sleep(10000);
    const hidden = {
      takeovers:
        (await tab.evaluate(() => window.takeovers)) - before.takeovers,
      reads: (await tab.evaluate(() => window.reads)) - before.reads,
      connections: proxy.connections() - before.connections,
    };
    assert.ok(
      hidden.takeovers <= 2,
      `takeovers while hidden: ${JSON.stringify(hidden)}`,
    );
    assert.equal(
      hidden.reads,
      0,
      `listener calls while hidden: ${JSON.stringify(hidden)}`,
    );
    assert.equal(
      hidden.connections,
      0,
      `connections while hidden: ${JSON.stringify(hidden)}`,
    );

    const shown = Date.now();
    await visibility(tab, "visible");
    await eventually(
      () =>
        tab.evaluate(
          () =>
            window.db.sync.current().connection === "connected" ||
            window.db.sync.current().connection,
        ),
      "the tab shown again connects",
      5000,
    );
    const took = Date.now() - shown;
    assert.ok(took < 1900, `the tab shown again connected after ${took} ms`);
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    relay.stop();
    await proxy.close();
  }
});
