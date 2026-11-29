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
        conflicts: "conflicts" in moved,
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
  assert.equal(result.conflicts, false, "conflicts waits for the owner (Q1)");
  assert.deepEqual(result.there, {
    title: "A",
    space: result.shared,
    project: null,
  });
  assert.deepEqual(result.trace, {
    $id: result.note,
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
