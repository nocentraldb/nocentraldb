// A pairing that waits while its page is hidden (NOC-1071): a single tab
// posts a request to a Rust device's account, as pairTwoWords.e2e.test.mjs
// does, and its page is hidden and shown again, as when a person switches
// to another app on a phone and back. The request must still be taken up:
// the Rust device's challenge reaches the tab, and its answer pairs it.
//
// How the page is hidden: its visibilityState reads "hidden" and a
// visibilitychange event fires, as frozen.e2e.test.mjs does, since
// Playwright cannot hide a page itself.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { engine, launch } from "./engine.mjs";
import { buildPeer, prebuiltPeer, startPeer, startProxy } from "./peer.mjs";
import { startRelay } from "./relay.mjs";
import { startServer } from "./server.mjs";

let server;
let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") {
    prebuilt();
    prebuiltPeer();
  } else {
    build();
    buildPeer();
  }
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

/** Sets what `page`'s visibilityState reads, and fires visibilitychange, as switching away from it and back does. */
const visibility = (page, state) =>
  page.evaluate((state) => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => state,
    });
    document.dispatchEvent(new Event("visibilitychange"));
  }, state);

test(`a ${engine} tab whose page is hidden and shown while its pairing request waits is still paired`, async () => {
  const proxy = await startProxy();
  const rust = await startPeer(LOCK, proxy.url);
  const relay = await startRelay(["--allow-invitation", rust.invitation]);
  const context = await browser.newContext();
  const tab = await context.newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  try {
    proxy.lead(relay.url);
    await rust.ask("resume");
    const [space] = (await rust.ask("create")).split(" ");
    await rust.ask("synced");
    await rust.ask("follow");
    const identity = await rust.ask("identity");

    await tab.goto(`${server.url}/`);
    await tab.waitForFunction(() => window.ready === true);
    await tab.evaluate(
      async ({ lock, MODEL, url, identity }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const db = await nc.open({
          model,
          lock,
          name: "requesting",
          pairing: "request",
          relay: url,
        });
        const start = Date.now();
        for (;;) {
          try {
            const request = await db.account.requestPairing({ identity });
            const outcome = (promise) =>
              promise.then(
                (value) => ({ value }),
                (error) => ({ code: error.code, reason: error.reason }),
              );
            window.tab = {
              db,
              request,
              challenged: outcome(request.challenged),
              completed: outcome(request.completed),
            };
            return;
          } catch (error) {
            if (error.code !== "unknownMailbox" || Date.now() - start > 30000) {
              throw error;
            }
            await new Promise((resolve) => setTimeout(resolve, 100));
          }
        }
      },
      { lock, MODEL, url: proxy.url, identity },
    );

    // The person switches to another app and back.
    await visibility(tab, "hidden");
    await new Promise((resolve) => setTimeout(resolve, 1000));
    await visibility(tab, "visible");
    await new Promise((resolve) => setTimeout(resolve, 1000));

    const positions = (await rust.ask("challenge")).split(" ").map(Number);
    const challenge = await tab.evaluate(async () => {
      const got = await window.tab.challenged;
      return got.value
        ? { positions: [...got.value.positions], words: [...got.value.words] }
        : got;
    });
    assert.deepEqual(challenge.positions, positions, JSON.stringify(challenge));

    const added = await rust.ask(`accept ${challenge.words.join(" ")}`);
    assert.equal(added, space);
    const completed = await tab.evaluate(async () => {
      const got = await window.tab.completed;
      return got.value ? got.value.notices.map((n) => n.code) : got;
    });
    assert.deepEqual(completed, ["devicePaired"], JSON.stringify(completed));
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    rust.stop();
    relay.stop();
    await proxy.close();
  }
});
