// An open rich-text binding in a hidden tab (NOC-1073). The tab gives the
// database up when its page is hidden (NOC-332), and each call it makes
// takes the database over again in a new core (NOC-1063). On each
// takeover the binding renewed its lease, which is a call, so a hidden
// tab with an editor open took the database over again and again, and an
// edit made there in code met a core without its lease and never
// settled. The page and the lock are richText.e2e.test.mjs's, as in
// richTextHidden.e2e.test.mjs. Run as sdk.e2e.test.mjs is: by the task
// `repo:sdk-browser`, not by `pnpm gates`.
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

const open = async (context) => {
  const tab = await (context ?? (await browser.newContext())).newPage();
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

/** Counts the takeovers of the database `name` from beside the page's tabs: each new owner says so on the tabs' channel. */
const countTakeovers = (name) => {
  window.takeovers = 0;
  new BroadcastChannel(`nocentraldb/${name}`).onmessage = (message) => {
    if (message.data?.kind === "owner") window.takeovers += 1;
  };
};

test("a hidden tab with an open binding settles after one call", async () => {
  const { tab, errors } = await open();
  const result = await tab.evaluate(
    async ({ lock, countTakeovers }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name: "calls" });
      window.space = await window.db.spaces.create();
      const { ids } = await window.space.create(model.tasks, { title: "Note" });
      const editor = await window.space.richText(model.tasks, ids[0], "body");
      window.append(editor, "Text");
      await editor.hidden();
      new Function(`return ${countTakeovers}`)()("calls");
      window.setVisible(false);
      await new Promise((resolve) => setTimeout(resolve, 500));
      // One call, as an app's timer makes.
      await window.db.spaces.list();
      await new Promise((resolve) => setTimeout(resolve, 10000));
      const takeovers = window.takeovers;
      window.setVisible(true);
      await editor.close();
      await window.db.close();
      return { takeovers };
    },
    { lock, countTakeovers: String(countTakeovers) },
  );
  assert.deepEqual(errors, []);
  assert.ok(result.takeovers <= 2, `takeovers in 10 s: ${result.takeovers}`);
});

test("an edit made in code while the page is hidden is stored, with a few takeovers", async () => {
  const { tab, errors } = await open();
  const result = await tab.evaluate(
    async ({ lock, countTakeovers }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name: "edit" });
      window.space = await window.db.spaces.create();
      const { ids } = await window.space.create(model.tasks, { title: "Note" });
      window.note = ids[0];
      const editor = await window.space.richText(model.tasks, ids[0], "body");
      window.append(editor, "Vorher");
      await editor.hidden();
      new Function(`return ${countTakeovers}`)()("edit");
      window.setVisible(false);
      await new Promise((resolve) => setTimeout(resolve, 500));
      // Made in code, as an app's sync of another source does.
      window.append(editor, "Im Hintergrund");
      const stored = await window
        .until("the store reads the edit made while hidden", async () =>
          (await window.read())?.includes("Im Hintergrund"),
        )
        .then(
          () => true,
          () => false,
        );
      await new Promise((resolve) => setTimeout(resolve, 3000));
      const takeovers = window.takeovers;
      window.setVisible(true);
      await editor.close();
      await window.db.close();
      return { stored, takeovers };
    },
    { lock, countTakeovers: String(countTakeovers) },
  );
  assert.deepEqual(errors, []);
  assert.equal(result.stored, true, "the edit made while hidden is stored");
  assert.ok(result.takeovers <= 8, `takeovers: ${result.takeovers}`);
});

test("a binding shown again shows what another tab wrote while it was hidden", async () => {
  const context = await browser.newContext();
  const hidden = await open(context);
  const visible = await open(context);
  const note = await hidden.tab.evaluate(async (lock) => {
    const { nc, model } = window;
    window.db = await nc.open({ model, lock, name: "shared" });
    window.space = await window.db.spaces.create();
    const { ids } = await window.space.create(model.tasks, { title: "Note" });
    window.note = ids[0];
    window.editor = await window.space.richText(model.tasks, ids[0], "body");
    window.append(window.editor, "Erster");
    await window.editor.hidden();
    window.setVisible(false);
    return { space: window.space.id, note: ids[0] };
  }, lock);
  // The other tab, visible, owns the database all the time from now on.
  await visible.tab.evaluate(
    async ({ lock, note }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name: "shared" });
      window.space = await window.db.spaces.get(note.space);
      const editor = await window.space.richText(
        model.tasks,
        note.note,
        "body",
      );
      await window.until("the other tab reads the first paragraph", () =>
        window.paragraphs(editor).includes("Erster"),
      );
      window.append(editor, "Zweiter");
      await editor.hidden();
      await editor.close();
    },
    { lock, note },
  );
  const shown = await hidden.tab.evaluate(async () => {
    await new Promise((resolve) => setTimeout(resolve, 500));
    window.setVisible(true);
    return window
      .until("the binding shown again shows the other tab's paragraph", () =>
        window.paragraphs(window.editor).includes("Zweiter"),
      )
      .then(
        () => window.paragraphs(window.editor),
        (error) => String(error),
      );
  });
  assert.deepEqual([...hidden.errors, ...visible.errors], []);
  assert.deepEqual(shown, ["Erster", "Zweiter"]);
  await context.close();
});
