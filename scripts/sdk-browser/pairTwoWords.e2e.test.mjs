// Pairing without a scan in the browser (NOC-935; RFC 0019, "A request
// without a scan" and "The challenge"): a tab's database, opened with the
// TypeScript SDK and `pairing: "request"`, posts a request to the account
// of a native Rust device with `account.requestPairing`; the Rust device,
// the example browser_peer (peer.mjs), follows the account's requests and
// challenges it, the tab shows only the two words of `request.challenged`,
// and the Rust device accepts with those two words. Then the tab reads the
// account's space, and the Rust device reads the tab's write.
//
// The relay lets the Rust device's account create spaces
// (`--allow-invitation`). Both reach it through the proxy of peer.mjs, so
// the Rust device can start before the relay that allows it.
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

test(`a ${engine} tab shows only two words and a Rust device pairs it with them through the relay`, async () => {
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
    // The Rust device's account holds a space and follows its mailbox, so
    // the relay serves the mailbox.
    const [space, task] = (await rust.ask("create")).split(" ");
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
            window.tab = { db, model, request };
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
    const shownBefore = await tab.evaluate(() => {
      const { request } = window.tab;
      return ["fingerprint", "fingerprintWords"].filter(
        (key) => key in request,
      );
    });
    assert.deepEqual(
      shownBefore,
      [],
      "the request object shows no fingerprint",
    );

    const positions = (await rust.ask("challenge")).split(" ").map(Number);
    const challenge = await tab.evaluate(async () => {
      const { positions, words } = await window.tab.request.challenged;
      return { positions: [...positions], words: [...words] };
    });
    assert.deepEqual(challenge.positions, positions);
    assert.equal(challenge.words.length, 2);

    const added = await rust.ask(`accept ${challenge.words.join(" ")}`);
    assert.equal(added, space);

    const paired = await tab.evaluate(
      async ({ space, task }) => {
        const { db, model, request } = window.tab;
        const { notices } = await request.completed;
        const waitFor = async (what, done) => {
          const start = Date.now();
          for (;;) {
            const value = await done();
            if (value) return value;
            if (Date.now() - start > 30000)
              throw new Error(`${what}: not in time`);
            await new Promise((resolve) => setTimeout(resolve, 50));
          }
        };
        const project = await waitFor("the tab holds the space", () =>
          db.spaces.get(space).catch(() => null),
        );
        const ofRust = await waitFor(
          "the tab holds the Rust device's task",
          () => project.get(model.tasks, task),
        );
        const [written] = (
          await project.create(model.tasks, { title: "from the tab" })
        ).ids;
        await waitFor("synced", () => {
          const status = db.sync.current();
          return status.connection === "connected" && status.unconfirmed === 0;
        });
        return {
          codes: notices.map((notice) => notice.code),
          identity: db.account.identity,
          title: ofRust.title,
          written,
        };
      },
      { space, task },
    );
    assert.equal(paired.codes[0], "devicePaired");
    assert.equal(paired.identity, identity);
    assert.equal(paired.title, "from Rust");

    await rust.ask(`holds ${space} ${paired.written}`);
    const [read] = JSON.parse(
      await rust.ask(`read ${space} ${paired.written}`),
    );
    assert.equal(read.title, "from the tab");
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    rust.stop();
    relay.stop();
    await proxy.close();
  }
});
