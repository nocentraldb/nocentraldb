// End to end with a browser (NOC-178; the last step of NOC-66, "the
// browser"): a browser tab with the TypeScript SDK and a Rust device with
// the Rust SDK share a space through the local relay server on SQLite, as
// the Rust SDK's own two-device test does (two_devices.rs). The Rust device
// creates the space and adds the tab with `members().add` and the tab's
// invitation, once its fingerprint is compared; both write, also
// concurrently into one object while the network is cut; both sync, and
// their reads compare equal (GENESIS.md, "Convergence"). The tab's task
// links a project, set on create and moved on update, and the Rust device
// reads that link as an object id (NOC-353). Each writes a reference
// (`customer`) on its own task, which the other reads as `{ space, id }`,
// and then clears the reference the other wrote (NOC-354).
//
// Both reach the relay through a proxy the test cuts. Each is of its own
// account; the relay lets the Rust device's account create spaces
// (`--allow-invitation`), and the tab only as a member.
//
// A second test carries a rich-text field across the two SDKs (NOC-591):
// the Rust device, built with the compiler cfg `ncdb_rich_text`
// (peer.mjs), writes a first document with `RichText::from_markdown` and
// the tab reads the same Markdown after sync; the tab writes one with
// `nc.richText.fromMarkdown` and the Rust device reads the same Markdown.
// A rich-text write by a member of another account than the space's
// creating account is refused (NOC-608), so each writes into a space its
// own account created and adds the other to it; the relay lets both
// accounts create spaces.
//
// It runs in the engine SDK_BROWSER_ENGINE names (engine.mjs).
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

/** The tab's model: the test lock's model, as crates/nocentraldb/tests/model/model.ts declares it. */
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

/** Code the tab runs in the page, where `window.tab` holds its database. */
const TAB = `
  window.waitFor = async (what, done) => {
    const start = Date.now();
    for (;;) {
      const value = await done();
      if (value) return value;
      if (Date.now() - start > 30000) throw new Error(what + ": not in time");
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
  };
  window.synced = () =>
    window.waitFor("synced", () => {
      const status = window.tab.db.sync.current();
      return status.connection === "connected" && status.unconfirmed === 0;
    });
  window.read = async (space, ids) => {
    const { db, model } = window.tab;
    const project = await db.spaces.get(space);
    const tasks = [];
    for (const id of ids) {
      const task = await project.get(model.tasks, id);
      tasks.push(
        task && {
          id: task.$id,
          deleted: task.$deleted,
          title: task.title ?? null,
          status: task.status ?? null,
          priority: task.priority ?? null,
          tags: [...(task.tags ?? [])].sort(),
          project: task.project ?? null,
          customer: task.customer ?? null,
        },
      );
    }
    return tasks;
  };
`;

test(`a ${engine} tab and a Rust device share a space through the local relay and read the same`, async () => {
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

    await tab.goto(`${server.url}/`);
    await tab.waitForFunction(() => window.ready === true);
    await tab.addScriptTag({ content: TAB });
    const invited = await tab.evaluate(
      async ({ lock, MODEL, url }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const db = await nc.open({ model, lock, name: "tab", relay: url });
        window.tab = { db, model };
        await window.waitFor(
          "connected",
          () => db.sync.current().connection === "connected",
        );
        const invitation = await db.invitation();
        return {
          text: String(invitation),
          fingerprint: invitation.fingerprint,
        };
      },
      { lock, MODEL, url: proxy.url },
    );

    // The Rust device creates the space and adds the tab, comparing the
    // fingerprint the tab shows.
    const [space, shared] = (await rust.ask("create")).split(" ");
    const added = await rust.ask(
      `add ${space} ${invited.text} ${invited.fingerprint}`,
    );
    assert.equal(added, "MemberAdded");
    await rust.ask("synced");

    // The tab stays connected: the relay tells it that it was added.
    const { task: ofTab, projects } = await tab.evaluate(
      async ({ space, shared }) => {
        const { db, model } = window.tab;
        const project = await window.waitFor("the tab holds the space", () =>
          db.spaces.get(space).catch(() => null),
        );
        await window.waitFor("the tab holds the Rust device's task", () =>
          project.get(model.tasks, shared),
        );
        let task;
        const projects = [];
        await project.write((tx) => {
          projects.push(tx.create(model.projects, { name: "first" }));
          projects.push(tx.create(model.projects, { name: "second" }));
          task = tx.create(model.tasks, {
            title: "from the tab",
            priority: 2,
            project: projects[0],
            customer: { space, id: projects[0] },
          });
        });
        await window.synced();
        return { task, projects };
      },
      { space, shared },
    );
    await rust.ask(`holds ${space} ${ofTab}`);
    await rust.ask("synced");

    // Concurrent writes into one object: neither sees the other's change
    // before it writes its own.
    proxy.cut();
    await rust.ask(`update ${space} ${shared}`);
    await rust.ask(`refer ${space} ${shared} ${space} ${projects[0]}`);
    await tab.evaluate(
      async ({ space, shared, ofTab, moved }) => {
        const { db, model, nc } = { ...window.tab, nc: window.nc };
        const project = await db.spaces.get(space);
        await project.write((tx) => {
          tx.update(model.tasks, shared, {
            title: "the tab's title",
            tags: nc.add("y"),
            priority: 5,
          });
          tx.update(model.tasks, ofTab, {
            status: "done",
            project: moved,
            customer: { space, id: moved },
          });
        });
      },
      { space, shared, ofTab, moved: projects[1] },
    );
    proxy.restore();

    await rust.ask("synced");
    await tab.evaluate(() => window.synced());

    // Both hold all writes once each has the other's changes: the tags of
    // each, the tab's status, and the Rust device's reference. `update`
    // and `refer` are two changes of the Rust device, and the tab may fold
    // the first before the second arrives (NOC-577), so it waits on each.
    const ids = [shared, ofTab];
    const both = (tasks) =>
      tasks[0]?.tags.join() === "rust,x,y" &&
      tasks[0]?.customer?.id === projects[0] &&
      tasks[1]?.status === "done";
    const start = Date.now();
    let onRust;
    let onTab;
    for (;;) {
      onRust = JSON.parse(await rust.ask(`read ${space} ${ids.join(" ")}`));
      onTab = await tab.evaluate(({ space, ids }) => window.read(space, ids), {
        space,
        ids,
      });
      if (both(onRust) && both(onTab)) break;
      assert.ok(Date.now() - start < 30000, "both hold both writes in time");
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    assert.deepEqual(onTab, onRust);
    assert.deepEqual(onRust[0].tags, ["rust", "x", "y"]);
    assert.equal(onRust[0].priority, 5);
    assert.ok(
      ["Rust's title", "the tab's title"].includes(onRust[0].title),
      onRust[0].title,
    );
    assert.deepEqual(onRust[1], {
      id: ofTab,
      deleted: false,
      title: "from the tab",
      status: "done",
      priority: 2,
      tags: [],
      project: projects[1],
      customer: { space, id: projects[1] },
    });
    assert.equal(onRust[0].project, null);
    // The tab reads the reference the Rust device wrote.
    assert.deepEqual(onTab[0].customer, { space, id: projects[0] });

    // Each clears the reference the other wrote; both read it cleared.
    await rust.ask(`refer ${space} ${ofTab} null`);
    await tab.evaluate(
      async ({ space, shared }) => {
        const { db, model } = window.tab;
        const project = await db.spaces.get(space);
        await project.update(model.tasks, shared, { customer: null });
        await window.synced();
      },
      { space, shared },
    );
    await rust.ask("synced");
    const cleared = (tasks) =>
      tasks[0]?.customer === null && tasks[1]?.customer === null;
    const clearing = Date.now();
    for (;;) {
      onRust = JSON.parse(await rust.ask(`read ${space} ${ids.join(" ")}`));
      onTab = await tab.evaluate(({ space, ids }) => window.read(space, ids), {
        space,
        ids,
      });
      if (cleared(onRust) && cleared(onTab)) break;
      assert.ok(Date.now() - clearing < 30000, "both read both clears in time");
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    assert.deepEqual(onTab, onRust);
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    rust.stop();
    relay.stop();
    await proxy.close();
  }
});

/** The test lock, with a rich-text `body` on tasks and its vocabulary. */
const richLock = (() => {
  const base = JSON.parse(JSON.stringify(lock));
  base.collections.tasks.fields.body = {
    rule: 1,
    since: 3,
    type: "ncdb/richText",
    vocabulary: { marks: ["bold"], nodes: ["paragraph"] },
  };
  return base;
})();

/** The tab's model of `richLock`. */
const RICH_MODEL = MODEL.replace(
  "title: nc.string(),",
  'title: nc.string(),\n      body: nc.richText({ vocabulary: { nodes: ["paragraph"], marks: ["bold"] } }),',
);

test(`a rich-text field written by a Rust device reads the same in a ${engine} tab, and the reverse`, async () => {
  const dir = mkdtempSync(join(tmpdir(), "sdk-browser-rich-lock-"));
  const lockFile = join(dir, "model.lock.json");
  writeFileSync(lockFile, JSON.stringify(richLock));
  const proxy = await startProxy();
  const rust = await startPeer(lockFile, proxy.url);
  const context = await browser.newContext();
  const tab = await context.newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  let relay;
  try {
    await tab.goto(`${server.url}/`);
    await tab.waitForFunction(() => window.ready === true);
    await tab.addScriptTag({ content: TAB });
    // The tab opens before the relay starts, which allows its account too;
    // the proxy holds its connection until it leads to the relay.
    const invited = await tab.evaluate(
      async ({ lock, MODEL, url }) => {
        const { nc } = window;
        const model = new Function("nc", `return ${MODEL}`)(nc);
        const db = await nc.open({ model, lock, name: "rich-tab", relay: url });
        window.tab = { db, model };
        const invitation = await db.invitation();
        return {
          text: String(invitation),
          fingerprint: invitation.fingerprint,
        };
      },
      { lock: richLock, MODEL: RICH_MODEL, url: proxy.url },
    );
    relay = await startRelay([
      "--allow-invitation",
      rust.invitation,
      "--allow-invitation",
      invited.text,
    ]);
    proxy.lead(relay.url);
    await rust.ask("resume");
    await tab.evaluate(() =>
      window.waitFor(
        "connected",
        () => window.tab.db.sync.current().connection === "connected",
      ),
    );

    // The Rust device writes into its own space, which it adds the tab to.
    const written = "Written in **Rust**, read in the tab: café — ✓.";
    const [ofRust] = (await rust.ask("create")).split(" ");
    const rustTask = await rust.ask(`rich ${ofRust} ${written}`);
    assert.equal(
      await rust.ask(`add ${ofRust} ${invited.text} ${invited.fingerprint}`),
      "MemberAdded",
    );
    assert.equal(
      JSON.parse(await rust.ask(`markdown ${ofRust} ${rustTask}`)),
      written,
    );
    await rust.ask("synced");
    const onTab = await tab.evaluate(
      async ({ space, id }) => {
        const { db, model } = window.tab;
        const project = await window.waitFor("the tab holds the space", () =>
          db.spaces.get(space).catch(() => null),
        );
        const task = await window.waitFor("the tab holds the task", () =>
          project.get(model.tasks, id),
        );
        return task.body;
      },
      { space: ofRust, id: rustTask },
    );
    assert.equal(onTab, written);

    // The reverse: the tab writes into its own space, which it adds the
    // Rust device to, comparing the fingerprint the Rust device shows.
    const shown = await rust.ask("fingerprint");
    const fromTab = "Written in the **tab**, read in Rust: naïve — ✓.";
    const {
      space: ofTab,
      id: tabTask,
      unconfirmed,
      notice,
    } = await tab.evaluate(
      async ({ text, markdown }) => {
        const { db, model } = window.tab;
        const { nc } = window;
        const project = await db.spaces.create();
        const { ids } = await project.create(model.tasks, {
          title: "from the tab",
          body: nc.richText.fromMarkdown(markdown),
        });
        const invitation = nc.invitation(text);
        const unconfirmed = await project.members
          .add(invitation, { role: "writer" })
          .then(
            () => "added",
            (error) => ({ code: error.code, fingerprint: error.fingerprint }),
          );
        const added = await project.members.add(invitation, {
          role: "writer",
          fingerprint: unconfirmed.fingerprint,
        });
        await window.synced();
        return {
          space: project.id,
          id: ids[0],
          unconfirmed,
          notice: added.notice.code,
        };
      },
      { text: rust.invitation, markdown: fromTab },
    );
    assert.deepEqual(unconfirmed, {
      code: "unknownAccount",
      fingerprint: shown,
    });
    assert.equal(notice, "memberAdded");
    await rust.ask(`holds ${ofTab} ${tabTask}`);
    assert.equal(
      JSON.parse(await rust.ask(`markdown ${ofTab} ${tabTask}`)),
      fromTab,
    );
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
    rust.stop();
    relay?.stop();
    await proxy.close();
    rmSync(dir, { recursive: true, force: true });
  }
});
