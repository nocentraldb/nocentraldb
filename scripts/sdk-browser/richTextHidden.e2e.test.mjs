// An open rich-text binding keeps working after its page was hidden and
// shown again (NOC-647). A phone freezes a hidden page, so the tab that
// owns the database gives it up when its page is hidden and takes it over
// with a new worker when it is shown (NOC-332). The binding's lease lived
// in the old worker. Once the page is shown again, the open binding still
// pulls what another binding writes and still writes what is typed, and
// what it wrote as the page went hidden is not lost. The page and the
// lock are richText.e2e.test.mjs's. Run as sdk.e2e.test.mjs is: by the
// task `repo:sdk-browser`, not by `pnpm gates`.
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
  window.nc = nc;
  window.Y = Y;
  window.ready = true;
</script>`;

const open = async () => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.route(`${server.url}/hidden.html`, (route) =>
    route.fulfill({ body: html, contentType: "text/html; charset=utf-8" }),
  );
  await routeModules(tab, server.url);
  await tab.goto(`${server.url}/hidden.html`);
  await tab.waitForFunction(() => window.ready === true);
  await tab.evaluate((MODEL) => {
    const { nc, Y } = window;
    window.model = new Function("nc", `return ${MODEL}`)(nc);
    // The page's visibility, as a phone switching apps changes it.
    let state = "visible";
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      get: () => state,
    });
    window.setVisible = (visible) => {
      state = visible ? "visible" : "hidden";
      document.dispatchEvent(new Event("visibilitychange"));
    };
    window.until = async (what, check) => {
      const start = Date.now();
      for (;;) {
        const got = await check();
        if (got) return got;
        if (Date.now() - start > 10000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    };
    window.paragraphs = (body) =>
      body.doc
        .getXmlFragment("default")
        .toArray()
        .map((block) => block.toArray().map(String).join(""));
    window.append = (body, text) => {
      const paragraph = new Y.XmlElement("paragraph");
      paragraph.insert(0, [new Y.XmlText(text)]);
      const root = body.doc.getXmlFragment("default");
      root.insert(root.length, [paragraph]);
    };
    window.read = async () =>
      (await window.space.get(window.model.tasks, window.note)).body;
  }, MODEL);
  return { tab, errors };
};

test("an open binding pulls and writes after its page was hidden and shown again", async () => {
  const { tab, errors } = await open();
  const result = await tab.evaluate(async (lock) => {
    const { nc, model } = window;
    window.db = await nc.open({ model, lock, name: "hidden" });
    window.space = await window.db.spaces.create();
    const { ids } = await window.space.create(model.tasks, { title: "Note" });
    window.note = ids[0];
    const open = () => window.space.richText(model.tasks, ids[0], "body");
    const editor = await open();
    window.append(editor, "Probieren wir das mal");
    await editor.hidden();
    // The page is hidden, and its last edit is written as it goes.
    window.append(editor, "Vor dem Wechsel");
    window.setVisible(false);
    await new Promise((resolve) => setTimeout(resolve, 300));
    window.setVisible(true);
    await window.until("the store reads the note again", async () =>
      (await window.read())?.includes("Probieren"),
    );
    // Another binding, as the other browser's edit arrives, writes a paragraph.
    const other = await open();
    window.append(other, "Und wie geht es weiter?");
    await other.close();
    const pulled = await window
      .until("the open binding pulls the other's paragraph", () =>
        window.paragraphs(editor).includes("Und wie geht es weiter?"),
      )
      .then(
        () => true,
        () => false,
      );
    // What is typed into the open binding is written.
    window.append(editor, "Aha oder?");
    await editor.hidden();
    const status = editor.status;
    const read = await window.read();
    await editor.close();
    await window.db.close();
    return { pulled, status, read, shown: window.paragraphs(editor) };
  }, lock);
  assert.deepEqual(errors, []);
  assert.equal(
    result.pulled,
    true,
    "the open binding pulls after the page was shown",
  );
  assert.deepEqual(result.status, { status: "shown" });
  // The edit written as the page went hidden is written again under the
  // new lease, after the other binding's paragraph, which it never saw:
  // the two are concurrent, and Yjs orders them by client id.
  const [first, a, b, last, ...rest] = result.read.split("\n\n");
  assert.deepEqual(
    [first, [a, b].sort(), last, rest],
    [
      "Probieren wir das mal",
      ["Und wie geht es weiter?", "Vor dem Wechsel"],
      "Aha oder?",
      [],
    ],
  );
});

// The write a binding makes as its page goes hidden, on its own: the tab
// gives the database up inside the hide handler, so the write reaches the
// worker the tab runs once the page is shown again, which writes it under
// the binding's renewed lease. Nothing is lost, and the binding stays
// shown.
test("what a binding writes as its page goes hidden is written once the page is shown again", async () => {
  const { tab, errors } = await open();
  const result = await tab.evaluate(async (lock) => {
    const { nc, model } = window;
    window.db = await nc.open({ model, lock, name: "hiding" });
    window.space = await window.db.spaces.create();
    const { ids } = await window.space.create(model.tasks, { title: "Note" });
    window.note = ids[0];
    const editor = await window.space.richText(model.tasks, ids[0], "body");
    window.append(editor, "Probieren wir das mal");
    await editor.hidden();
    // Typed just before the switch, and written by the hide handler.
    window.append(editor, "Vor dem Wechsel");
    window.setVisible(false);
    await new Promise((resolve) => setTimeout(resolve, 300));
    window.setVisible(true);
    const read = await window.until(
      "the store reads the last paragraph",
      async () => {
        const body = await window.read();
        return body?.includes("Vor dem Wechsel") && body;
      },
    );
    const status = editor.status;
    await editor.close();
    await window.db.close();
    return { read, status };
  }, lock);
  assert.deepEqual(errors, []);
  assert.equal(result.read, "Probieren wir das mal\n\nVor dem Wechsel");
  assert.deepEqual(result.status, { status: "shown" });
});
