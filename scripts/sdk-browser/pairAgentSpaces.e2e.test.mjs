// A browser device pairs a Rust agent into the spaces the person chose,
// in one step (NOC-1004; RFC 0010, "Which spaces an agent joins"; RFC
// 0019, "A request without a scan" and "In the SDK"; Carsten, 2026-12-12,
// NOC-925; 2026-12-13, NOC-929): the Rust agent, the example browser_peer
// opened with `agent` (peer.mjs), waits to be paired and posts a request to
// the tab's account; the tab follows the account's requests, challenges
// it, and accepts it with the two words the agent shows and two spaces,
// each with its role. The agent then reads both spaces, and the tab reads
// the agent's write in the space where it is a writer.
//
// The relay lets the tab's account create spaces (`--allow-invitation`).
//
// It runs in the engine SDK_BROWSER_ENGINE names (engine.mjs).
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { engine, launch } from "./engine.mjs";
import { buildPeer, prebuiltPeer, startPeer } from "./peer.mjs";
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

test(`a ${engine} tab pairs a Rust agent into two spaces, each with its role, with the two words it shows`, async () => {
  const context = await browser.newContext();
  const tab = await context.newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.goto(`${server.url}/`);
  await tab.waitForFunction(() => window.ready === true);
  // The tab's invitation, for the relay to let its account create spaces.
  const invitation = await tab.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "laptop" });
      const invitation = String(await db.invitation());
      await db.close();
      return invitation;
    },
    { lock, MODEL },
  );
  const relay = await startRelay(["--allow-invitation", invitation]);
  const agent = await startPeer(LOCK, relay.url, ["agent"]);
  try {
    // The tab's account holds two spaces, each with a task, and follows
    // its mailbox, so the relay serves the mailbox.
    const { identity, spaces } = await tab.evaluate(
      async ({ lock, MODEL, url }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const db = await nc.open({ model, lock, name: "laptop", relay: url });
        const spaces = [];
        for (const title of ["project", "notes"]) {
          const space = await db.spaces.create();
          const [task] = (await space.create(model.tasks, { title })).ids;
          spaces.push({ space: space.id, task });
        }
        const requests = db.account.pairingRequests();
        // The tab follows the mailbox while it subscribes.
        requests.subscribe(() => {});
        window.tab = { db, model, requests };
        return { identity: db.account.identity, spaces };
      },
      { lock, MODEL, url: relay.url },
    );
    await agent.ask("resume");
    await agent.ask(`request ${identity}`);

    const accepted = await tab.evaluate(async () => {
      const { requests } = window.tab;
      const start = Date.now();
      while (requests.current().length === 0) {
        if (Date.now() - start > 30000) throw new Error("no request in time");
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
      const [request] = requests.current();
      window.tab.request = request;
      await request.challenge();
      return { kind: request.kind, memberId: request.memberId };
    });
    assert.equal(accepted.kind, "agent");
    const words = (await agent.ask("shown")).split(" ");
    assert.equal(words.length, 2);

    const added = await tab.evaluate(
      async ({ spaces, words }) => {
        const { request } = window.tab;
        const { added, askAdmins } = await request.accept(words, {
          spaces: [
            { space: spaces[0].space },
            { space: spaces[1].space, role: "reader" },
          ],
        });
        return {
          added: added.map(({ space, notice }) => [space, notice.code]),
          askAdmins: [...askAdmins],
        };
      },
      { spaces, words },
    );
    assert.deepEqual(added.added, [
      [spaces[0].space, "agentAdded"],
      [spaces[1].space, "agentAdded"],
    ]);
    assert.deepEqual(added.askAdmins, []);
    assert.equal(await agent.ask("completed"), "AgentPaired");

    // The agent reads both spaces, and writes where it is a writer.
    await agent.ask(`holds ${spaces[0].space} ${spaces[0].task}`);
    await agent.ask(`holds ${spaces[1].space} ${spaces[1].task}`);
    const written = (await agent.ask(`create-in ${spaces[0].space}`)).trim();
    const read = await tab.evaluate(
      async ({ space, written, member }) => {
        const { db, model } = window.tab;
        const project = await db.spaces.get(space);
        const start = Date.now();
        for (;;) {
          const task = await project.get(model.tasks, written);
          if (task) {
            const roles = Object.fromEntries(
              (await project.members.list()).map((m) => [m.id, m.role]),
            );
            return { title: task.title, role: roles[member] };
          }
          if (Date.now() - start > 30000) throw new Error("no write in time");
          await new Promise((resolve) => setTimeout(resolve, 50));
        }
      },
      { space: spaces[0].space, written, member: accepted.memberId },
    );
    assert.equal(read.title, "from Rust");
    assert.equal(read.role, "writer");
    // In the second space the agent is the reader it was paired as.
    const second = await tab.evaluate(
      async ({ space, member }) => {
        const notes = await window.tab.db.spaces.get(space);
        const found = (await notes.members.list()).find((m) => m.id === member);
        return found?.role;
      },
      { space: spaces[1].space, member: accepted.memberId },
    );
    assert.equal(second, "reader");
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    agent.stop();
    relay.stop();
  }
});
