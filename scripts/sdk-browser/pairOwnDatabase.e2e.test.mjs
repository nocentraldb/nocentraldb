// A database of its own for a pending pairing (NOC-1036, as nexus-flow
// plans it, 2026-12-23): the page opens a dedicated named database with
// `pairing: "request"` and posts a request to a Rust device's account, as
// pairTwoWords.e2e.test.mjs does. When the person gives up, the page
// withdraws the request, closes the database and deletes it with
// `nc.deleteDatabase({ name })`, without `discardUnconfirmed`: a database
// waiting to be paired wrote nothing a relay must confirm. A withdrawal of
// a request no longer open, as after a lapse, rejects with
// `pairingExpired`, which the page ignores. The same name then opens a
// fresh database, waiting to be paired again.
//
// It runs in the engine SDK_BROWSER_ENGINE names (engine.mjs).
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

test(`in ${engine}, a pending pairing's own database is withdrawn, closed and deleted`, async () => {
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
    await rust.ask("create");
    await rust.ask("synced");
    await rust.ask("follow");
    const identity = await rust.ask("identity");

    await tab.goto(`${server.url}/`);
    await tab.waitForFunction(() => window.ready === true);
    const result = await tab.evaluate(
      async ({ lock, MODEL, url, identity }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const open = () =>
          nc.open({
            model,
            lock,
            name: "joining",
            pairing: "request",
            relay: url,
          });
        const db = await open();
        const start = Date.now();
        let request;
        for (;;) {
          try {
            request = await db.account.requestPairing({ identity });
            break;
          } catch (error) {
            if (error.code !== "unknownMailbox" || Date.now() - start > 30000) {
              throw error;
            }
            await new Promise((resolve) => setTimeout(resolve, 100));
          }
        }
        const completed = request.completed.then(
          () => "resolved",
          (error) => error.code,
        );
        await request.withdraw();
        const again = await request.withdraw().then(
          () => "resolved",
          (error) => error.code,
        );
        await db.close();
        await nc.deleteDatabase({ name: "joining" });
        const fresh = await open();
        const identityAfter = fresh.account.identity;
        await fresh.close();
        await nc.deleteDatabase({ name: "joining" });
        return { completed: await completed, again, identityAfter };
      },
      { lock, MODEL, url: proxy.url, identity },
    );
    assert.equal(result.completed, "pairingExpired");
    assert.equal(result.again, "pairingExpired", "a request no longer open");
    assert.equal(result.identityAfter, null, "a fresh database, not paired");
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    rust.stop();
    relay.stop();
    await proxy.close();
  }
});
