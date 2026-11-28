// End to end (NOC-464): an agent's anchored edits through the real worker,
// in Chromium, on the copy of the package whose core holds rich text
// (richTextCopy.mjs). `space.readRichText` reads a note's body with a
// version, `nc.richText.edit` writes edits at it, and the read of the
// object gives the edited Markdown; a quote that does not occur is refused
// with `anchorNotFound`; and the package's own core, which ships rich text
// (Carsten, NOC-603), reads and edits a field the same way. The edits need
// no Yjs. Run as richText.e2e.test.mjs is: by the task `repo:sdk-browser`,
// not by `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, DIST, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { routeModules } from "./importMap.mjs";
import {
  buildRichText,
  prebuiltRichText,
  RICH_TEXT_DIST,
} from "./richTextCopy.mjs";
import { startServer } from "./server.mjs";

let richTextServer;
let plainServer;
let browser;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") {
    prebuilt();
    prebuiltRichText();
  } else {
    build();
    buildRichText();
  }
  richTextServer = await startServer({ port: 0, dist: RICH_TEXT_DIST });
  plainServer = await startServer({ port: 0, dist: DIST });
  browser = await launch();
});

after(async () => {
  await browser?.close();
  await richTextServer?.close();
  await plainServer?.close();
});

/** The test lock, with a rich-text `body` on tasks. */
const lock = (() => {
  const base = JSON.parse(readFileSync(LOCK, "utf8"));
  base.collections.tasks.fields.body = {
    rule: 1,
    since: 3,
    type: "ncdb/richText",
  };
  return base;
})();

const MODEL = `nc.model({
  tasks: nc.collection({ title: nc.string(), body: nc.richText() }),
})`;

const page = `<!doctype html>
<meta charset="utf-8">
<script type="module">
  import { nc } from "/sdk/index.js";
  window.nc = nc;
  window.ready = true;
</script>`;

const open = async (server) => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.route(`${server.url}/rich-text-edit.html`, (route) =>
    route.fulfill({ body: page, contentType: "text/html; charset=utf-8" }),
  );
  await routeModules(tab, server.url);
  await tab.goto(`${server.url}/rich-text-edit.html`);
  await tab.waitForFunction(() => window.ready === true);
  return { tab, errors };
};

test("an agent reads a field with a version, edits it by quotes, and a read gives the edited Markdown", async () => {
  const { tab, errors } = await open(richTextServer);
  const result = await tab.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "edit" });
      const space = await db.spaces.create();
      const { ids } = await space.create(model.tasks, {
        body: nc.richText.fromMarkdown(
          "- one\n- two\n\nWe ship on **Friday**.",
        ),
      });
      const body = await space.readRichText(model.tasks, ids[0], "body");
      await space.update(model.tasks, ids[0], {
        body: nc.richText.edit(body.version, [
          { quote: "**Friday**", replacement: "**Monday**" },
          { after: "one", insert: "Added." },
          { append: "Last." },
        ]),
      });
      let code = "written";
      try {
        await space.update(model.tasks, ids[0], {
          body: nc.richText.edit(body.version, [
            { quote: "Saturday", replacement: "Sunday" },
          ]),
        });
      } catch (error) {
        code = error instanceof nc.Error ? error.code : String(error);
      }
      const read = (await space.get(model.tasks, ids[0])).body;
      await db.close();
      return { markdown: body.markdown, read, code };
    },
    { lock, MODEL },
  );
  assert.deepEqual(errors, []);
  assert.deepEqual(result, {
    markdown: "- one\n- two\n\nWe ship on **Friday**.",
    read: "- one\n- two\n\nAdded.\n\nWe ship on **Monday**.\n\nLast.",
    code: "anchorNotFound",
  });
});

test("the package's own core holds rich text: an agent reads a field and edits it by quotes", async () => {
  const { tab, errors } = await open(plainServer);
  const result = await tab.evaluate(
    async ({ lock, MODEL }) => {
      const { nc } = window;
      const model = new Function("nc", `return ${MODEL}`)(nc);
      const db = await nc.open({ model, lock, name: "plain-edit" });
      const space = await db.spaces.create();
      const { ids } = await space.create(model.tasks, {
        body: nc.richText.fromMarkdown("We ship on Friday."),
      });
      try {
        const body = await space.readRichText(model.tasks, ids[0], "body");
        await space.update(model.tasks, ids[0], {
          body: nc.richText.edit(body.version, [
            { quote: "Friday", replacement: "Monday" },
          ]),
        });
        return (await space.get(model.tasks, ids[0])).body;
      } catch (error) {
        return error instanceof nc.Error ? error.code : String(error);
      } finally {
        await db.close();
      }
    },
    { lock, MODEL },
  );
  assert.deepEqual(errors, []);
  assert.equal(result, "We ship on Monday.");
});
