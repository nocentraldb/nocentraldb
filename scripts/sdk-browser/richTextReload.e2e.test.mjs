// What is typed into an open rich-text binding survives the page going
// away within 100 ms of the last keystroke (NOC-648, NOC-655): a reload, a
// navigation to another page and a closed tab, in every engine. The
// binding writes after a pause in typing (RFC 0013, "An editor: the
// binding"), and at once when the page is hidden; the page that goes away
// hides itself first. The browser can end the worker with the unloading
// page before that write commits, so the binding also puts what is
// unanswered into the outbox in localStorage, synchronously, and the next
// open writes it (RFC 0013, "When the page goes away: the outbox"). Each
// case opens the database again in the same browser profile and reads the
// field; one finds a closed tab's edit in a tab that stayed open. Run as
// sdk.e2e.test.mjs is: by the task `repo:sdk-browser`, not by `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { routeModules, yjsModules } from "./importMap.mjs";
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

const lock = (() => {
  const base = JSON.parse(readFileSync(LOCK, "utf8"));
  base.collections.tasks.fields.body = {
    rule: 1,
    since: 3,
    type: "ncdb/richText",
    vocabulary: { marks: [], nodes: ["paragraph"] },
  };
  return base;
})();

const MODEL = `nc.model({
  tasks: nc.collection({
    title: nc.string(),
    body: nc.richText({ vocabulary: { nodes: ["paragraph"], marks: [] } }),
  }),
})`;

const html = `<!doctype html>
<meta charset="utf-8">
<script type="importmap">${JSON.stringify({ imports: yjsModules.entries })}</script>
<script type="module">
  import { nc } from "/sdk/index.js";
  import * as Y from "yjs";
  window.model = new Function("nc", ${JSON.stringify(`return ${MODEL}`)})(nc);
  window.nc = nc;
  window.append = (body, text) => {
    const paragraph = new Y.XmlElement("paragraph");
    paragraph.insert(0, [new Y.XmlText(text)]);
    const root = body.doc.getXmlFragment("default");
    root.insert(root.length, [paragraph]);
  };
  window.ready = true;
</script>`;

/** The time between the last keystroke and the page going away. */
const WITHIN_MS = 50;

/** A page of `context` on the test's page, ready. */
const page = async (context) => {
  const tab = await context.newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.route(`${server.url}/reload.html`, (route) =>
    route.fulfill({ body: html, contentType: "text/html; charset=utf-8" }),
  );
  await tab.route(`${server.url}/elsewhere.html`, (route) =>
    route.fulfill({
      body: "<!doctype html><p>elsewhere",
      contentType: "text/html",
    }),
  );
  await routeModules(tab, server.url);
  await tab.goto(`${server.url}/reload.html`);
  await tab.waitForFunction(() => window.ready === true);
  return { tab, errors };
};

/** Opens the database `name` in `tab`, creates a note and opens its body's binding; answers the note's space and id. */
const typeInto = (tab, name) =>
  tab.evaluate(
    async ({ lock, name }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name });
      const space = await window.db.spaces.create();
      const { ids } = await space.create(model.tasks, { title: "Note" });
      const editor = await space.richText(model.tasks, ids[0], "body");
      window.append(editor, "Written long before");
      await editor.hidden();
      window.editor = editor;
      return { space: space.id, note: ids[0] };
    },
    { lock, name },
  );

/** Types the last paragraph; it is still unwritten when the page goes away WITHIN_MS later. */
const typeLast = (tab) =>
  tab.evaluate(async (within) => {
    window.append(window.editor, "Typed just before");
    await new Promise((resolve) => setTimeout(resolve, within));
  }, WITHIN_MS);

/** The note's body, read in `tab` from the database opened again. */
const readBack = (tab, name, { space, note }) =>
  tab.evaluate(
    async ({ lock, name, space, note }) => {
      const { nc, model } = window;
      const db = await nc.open({ model, lock, name });
      const opened = await db.spaces.get(space);
      const body = (await opened.get(model.tasks, note))?.body;
      const editor = await opened.richText(model.tasks, note, "body");
      const shown = editor.doc
        .getXmlFragment("default")
        .toArray()
        .map((block) => block.toArray().map(String).join(""));
      await editor.close();
      await db.close();
      return { body, shown };
    },
    { lock, name, space, note },
  );

const BOTH = ["Written long before", "Typed just before"];

const expectBoth = (result) => {
  assert.equal(result.body, BOTH.join("\n\n"));
  assert.deepEqual(result.shown, BOTH);
};

test("a paragraph typed just before a reload is there after it", async () => {
  const context = await browser.newContext();
  const { tab, errors } = await page(context);
  const note = await typeInto(tab, "reload");
  await typeLast(tab);
  await tab.reload();
  await tab.waitForFunction(() => window.ready === true);
  expectBoth(await readBack(tab, "reload", note));
  assert.deepEqual(errors, []);
  await context.close();
});

test("a paragraph typed just before its tab closes is there in the next tab", async () => {
  const context = await browser.newContext();
  const { tab, errors } = await page(context);
  const note = await typeInto(tab, "close");
  await typeLast(tab);
  await Promise.all([
    tab.waitForEvent("close"),
    tab.close({ runBeforeUnload: true }),
  ]);
  const again = await page(context);
  expectBoth(await readBack(again.tab, "close", note));
  assert.deepEqual([...errors, ...again.errors], []);
  await context.close();
});

test("a paragraph typed just before a navigation away is there on coming back", async () => {
  const context = await browser.newContext();
  const { tab, errors } = await page(context);
  const note = await typeInto(tab, "navigate");
  await typeLast(tab);
  await tab.goto(`${server.url}/elsewhere.html`);
  await tab.goto(`${server.url}/reload.html`);
  await tab.waitForFunction(() => window.ready === true);
  expectBoth(await readBack(tab, "navigate", note));
  assert.deepEqual(errors, []);
  await context.close();
});

test("a paragraph typed just before a tab closes reaches the tab that stays open", async () => {
  const context = await browser.newContext();
  const stays = await page(context);
  const { tab, errors } = await page(context);
  const note = await typeInto(tab, "stays");
  await stays.tab.evaluate(
    async ({ lock }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name: "stays" });
    },
    { lock },
  );
  await typeLast(tab);
  await Promise.all([
    tab.waitForEvent("close"),
    tab.close({ runBeforeUnload: true }),
  ]);
  const body = await stays.tab.evaluate(
    async ({ space, note }) => {
      const { model, db } = window;
      const opened = await db.spaces.get(space);
      for (let tries = 0; tries < 100; tries += 1) {
        const body = (await opened.get(model.tasks, note))?.body;
        if (body?.includes("Typed just before")) return body;
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
      return (await opened.get(model.tasks, note))?.body;
    },
    note,
  );
  assert.equal(body, BOTH.join("\n\n"));
  assert.deepEqual([...errors, ...stays.errors], []);
  await context.close();
});
