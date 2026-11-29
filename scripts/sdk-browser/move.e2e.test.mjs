// End to end (NOC-476): moving an object to another space, through the
// TypeScript SDK in a browser on the real core (RFC 0016, "The SDK call and
// its notice"; RFC 0009, "Moving an object"). Run as sdk.e2e.test.mjs is:
// by the task `repo:sdk-browser`, in the engine SDK_BROWSER_ENGINE names,
// not by `pnpm gates`.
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

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

const MODEL = `nc.model({
  tasks: nc.collection(
    { title: nc.string(), priority: nc.int(), project: nc.link("projects") },
    { indexes: { byPriority: nc.index(["priority"]) } },
  ),
  projects: nc.collection({ name: nc.string() }),
})`;

test("space.move moves an object the SDK read; the old space reads its trace and refuses a write to it", async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);

  const result = await opened.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "move" });
      const personal = await db.spaces.create();
      const shared = await db.spaces.create();
      let project;
      const {
        ids: [, note],
      } = await personal.write((tx) => {
        project = tx.create(model.projects, { name: "P" });
        tx.create(model.tasks, { title: "A", priority: 1, project });
      });
      const read = await personal.get(model.tasks, note);

      const spread = await personal
        .move([{ ...read }], shared)
        .catch((error) => error.code);
      const moved = await personal.move([read], shared);
      const there = await shared.get(model.tasks, note);
      const trace = await personal.get(model.tasks, note);
      const write = await personal
        .update(model.tasks, note, { title: "B" })
        .catch((error) => error.code);
      const again = await personal
        .move([trace], shared)
        .catch((error) => error.code);
      // byPriority spans every space: the note shows once, in the new one.
      const { items } = await db.find(model.tasks.indexes.byPriority);
      await db.close();
      return {
        personal: personal.id,
        shared: shared.id,
        note,
        spread,
        notice: moved.notice.code,
        noticeText: moved.notice.text,
        ids: moved.ids,
        clearedLinks: moved.clearedLinks,
        conflicts: moved.conflicts,
        there: {
          title: there?.title,
          space: there?.$space,
          project: there?.project ?? null,
        },
        trace,
        write,
        again,
        inIndex: items.map((item) => item.$space),
      };
    },
    { lock, MODEL },
  );

  assert.equal(result.spread, "invalidValue");
  assert.equal(result.notice, "objectMoved");
  assert.match(result.noticeText, /keep the history/);
  assert.deepEqual(result.ids, [result.note]);
  assert.equal(result.clearedLinks, 1, "the project stayed behind");
  assert.deepEqual(result.conflicts, []);
  assert.deepEqual(result.there, {
    title: "A",
    space: result.shared,
    project: null,
  });
  assert.deepEqual(result.trace, {
    $id: result.note,
    $space: result.personal,
    $deleted: false,
    $moved: { space: result.shared },
  });
  assert.equal(result.write, "moved");
  assert.equal(result.again, "invalidValue");
  assert.deepEqual(
    result.inIndex,
    [result.shared],
    "the trace left the old space's index",
  );
  assert.deepEqual(errors, []);
});

/** A fresh page with the package loaded, and the errors it throws. */
const page = async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  return { page: opened, errors };
};

/** In a page: opens `name` as `window.db`, on the relay `url` when one is given, with `window.model` and `window.until`; resolves to its invitation's text. */
const openOn = (opened, name, url) =>
  opened.evaluate(
    async ({ lock, MODEL, name, url }) => {
      const { nc } = window;
      window.model = new Function("nc", `return ${MODEL}`)(nc);
      window.db = await nc.open({
        model: window.model,
        lock,
        name,
        relay: url,
      });
      // Resolves once `check` answers something other than undefined.
      window.until = async (what, check) => {
        const end = Date.now() + 30000;
        for (;;) {
          const found = await check().catch(() => undefined);
          if (found !== undefined) return found;
          if (Date.now() > end) throw new Error(`not in time: ${what}`);
          await new Promise((resolve) => setTimeout(resolve, 100));
        }
      };
      return String(await window.db.invitation());
    },
    { lock, MODEL, name, url },
  );

/** In a page: resolves once the relay holds every change of `window.db`. */
const confirmedAll = (opened) =>
  opened.evaluate(() =>
    window.until("every change confirmed", async () =>
      window.db.sync.current().unconfirmed === 0 ? true : undefined,
    ),
  );

test("an edit another device made offline while the object moved is a later edit, and carryOver writes it into the new space", async () => {
  const a = await page();
  const b = await page();
  // A's invitation, for the relay to let A's account create spaces.
  const own = await openOn(a.page, "a");
  await a.page.evaluate(() => window.db.close());
  const relay = await startRelay(["--allow-invitation", own]);
  try {
    await openOn(a.page, "a", relay.url);
    const invitation = await openOn(b.page, "b", relay.url);

    // A's project with a task, and B a writer of it.
    const { project, shared, task } = await a.page.evaluate(
      async ({ invitation }) => {
        const { db, model, nc } = window;
        const project = await db.spaces.create();
        const shared = await db.spaces.create();
        const added = nc.invitation(invitation);
        const fingerprint = await project.members
          .add(added, { role: "writer" })
          .catch((error) => error.fingerprint);
        await project.members.add(added, { role: "writer", fingerprint });
        const {
          ids: [task],
        } = await project.create(model.tasks, { title: "first", priority: 1 });
        return { project: project.id, shared: shared.id, task };
      },
      { invitation },
    );
    await confirmedAll(a.page);

    // B holds the task, goes offline and edits it.
    await b.page.evaluate(
      async ({ project, task }) => {
        const { db, model, until } = window;
        const space = await until("B holds the task", async () => {
          const space = await db.spaces.get(project);
          return (await space.get(model.tasks, task)) ? space : undefined;
        });
        await db.sync.pause();
        await space.update(model.tasks, task, { title: "offline" });
      },
      { project, task },
    );

    // A moves the task while B is offline.
    await a.page.evaluate(
      async ({ project, shared, task }) => {
        const { db, model } = window;
        const space = await db.spaces.get(project);
        const read = await space.get(model.tasks, task);
        await space.move([read], await db.spaces.get(shared));
      },
      { project, shared, task },
    );
    await confirmedAll(a.page);
    await b.page.evaluate(() => window.db.sync.resume());
    await confirmedAll(b.page);

    const seen = await a.page.evaluate(
      async ({ project, shared, task }) => {
        const { db, model, until } = window;
        const space = await db.spaces.get(project);
        const later = await until("A lists B's later edit", async () => {
          const later = await space.moves.laterEdits();
          return later.length > 0 ? later : undefined;
        });
        const written = await space.moves.carryOver(later[0].edits);
        const there = await (await db.spaces.get(shared)).get(
          model.tasks,
          task,
        );
        const twice = await space.moves.conflicts();
        await db.close();
        return {
          later,
          change: typeof written.change,
          title: there?.title,
          twice,
        };
      },
      { project, shared, task },
    );
    await b.page.evaluate(() => window.db.close());

    assert.equal(seen.later.length, 1);
    const [object] = seen.later;
    assert.equal(object.id, task);
    assert.equal(object.space, shared);
    assert.equal(object.edits.length, 1);
    const [edit] = object.edits;
    assert.equal(edit.id, task);
    assert.equal(edit.kind, "set");
    assert.equal(edit.field, "title");
    assert.equal(edit.value, "offline");
    assert.equal(typeof edit.change, "string");
    assert.equal(typeof edit.position, "number");
    assert.equal("collection" in edit, false);
    assert.equal(seen.change, "string");
    assert.equal(seen.title, "offline", "the later edit carried over");
    assert.deepEqual(seen.twice, []);
    assert.deepEqual(a.errors, []);
    assert.deepEqual(b.errors, []);
  } finally {
    relay.stop();
  }
});
