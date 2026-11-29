// End to end (NOC-557): rendering never writes. An editor that opens or
// rebuilds on a document with URL-like text, or pulls such text, with Link's autolink on, writes
// nothing through the binding, in the engine SDK_BROWSER_ENGINE names
// (Chromium, Firefox or WebKit; CI runs all three). A person who types a URL
// still gets the link written, so autolink does run in the page. The page
// (tiptap/rebuild.mjs) runs the real binding and the real ncEditor over a
// fake core that counts the binding's writes. Run as sdk.e2e.test.mjs is:
// by the task `repo:sdk-browser`, not by `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { launch } from "./engine.mjs";
import { bundleRebuild, REBUILD_BUNDLE } from "./tiptap/bundle.mjs";

let browser;

before(async () => {
  await bundleRebuild();
  browser = await launch();
});

after(async () => {
  await browser?.close();
});

// Autolink links the last word of the first text block in a render that
// spans several, and the spike on NOC-555 saw "line.abc" linked.
const URL_LIKE = ["First line.abc", "Visit example.com", "Last."];

const open = async (options) => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(String(error)));
  await tab.setContent('<!doctype html><meta charset="utf-8"><body></body>');
  await tab.addScriptTag({ content: readFileSync(REBUILD_BUNDLE, "utf8") });
  await tab.waitForFunction(() => window.rebuild?.ready === true);
  await tab.evaluate((o) => {
    window.s = window.rebuild.setUp(o);
  }, options);
  return { tab, errors };
};

/** What the binding wrote, once it has closed and so written what it held. */
const written = (tab) =>
  tab.evaluate(async () => {
    await window.s.body.close();
    return {
      writes: window.s.writes.length,
      core: window.s.core.getXmlFragment("default").toString(),
    };
  });

test("opening an editor with autolink on URL-like text writes nothing", async () => {
  const { tab, errors } = await open({ paragraphs: URL_LIKE, autolink: true });
  const before = await tab.evaluate(() =>
    window.s.core.getXmlFragment("default").toString(),
  );
  await tab.waitForTimeout(50);
  const after = await written(tab);
  assert.equal(after.writes, 0);
  assert.equal(after.core, before);
  assert.ok(!after.core.includes("link"));
  assert.deepEqual(errors, []);
});

// y-sync's first render comes before its view's update hook, so a link
// appended to it stays in the editor unwritten, until the person's next
// edit, anywhere in the document, writes the whole difference.
test("after opening with autolink on URL-like text, a person's edit elsewhere writes only that edit", async () => {
  const { tab, errors } = await open({ paragraphs: URL_LIKE, autolink: true });
  assert.equal(
    await tab.evaluate(() => document.querySelectorAll("a").length),
    0,
  );
  await tab.evaluate(() => {
    const p = document.querySelector(".ProseMirror > p:last-child");
    p.closest(".ProseMirror").focus();
    document.getSelection().collapse(p.lastChild, p.lastChild.length);
  });
  await tab.keyboard.type("x");
  const after = await written(tab);
  assert.ok(after.writes > 0);
  assert.match(after.core, /Last\.x/);
  assert.ok(!after.core.includes("link"));
  assert.deepEqual(errors, []);
});

test("rebuilding an editor with autolink on URL-like text writes nothing", async () => {
  const { tab, errors } = await open({ paragraphs: URL_LIKE, autolink: true });
  await tab.evaluate(() => window.s.ben());
  await tab.waitForFunction(() => window.s.editors.length === 2, null, {
    timeout: 5000,
  });
  await tab.waitForTimeout(50);
  const after = await written(tab);
  assert.equal(after.writes, 0);
  assert.ok(!after.core.includes("link"));
  assert.deepEqual(errors, []);
});

// As at an open, a link appended to the render of a pull stays in the
// editor unwritten, until the person's next edit writes it.
test("after pulling another member's URL-like text with autolink on, a person's edit writes only that edit", async () => {
  const { tab, errors } = await open({ paragraphs: ["Hello"], autolink: true });
  await tab.evaluate(() => window.s.benParagraphs(["See example.com "]));
  await tab.waitForFunction(
    () => document.querySelectorAll(".ProseMirror > p").length === 2,
  );
  await tab.waitForTimeout(50);
  assert.equal(
    await tab.evaluate(() => document.querySelectorAll("a").length),
    0,
  );
  await tab.evaluate(() => window.s.caretAtEnd());
  await tab.keyboard.type("x");
  const after = await written(tab);
  assert.ok(after.writes > 0);
  assert.match(after.core, /Hellox/);
  assert.ok(!after.core.includes("link"));
  assert.deepEqual(errors, []);
});

test("a URL a person types is linked by autolink, and that is written", async () => {
  const { tab, errors } = await open({ paragraphs: ["Hello"], autolink: true });
  await tab.evaluate(() => window.s.caretAtEnd());
  await tab.keyboard.type(" see example.org ");
  const after = await written(tab);
  assert.ok(after.writes > 0);
  assert.match(after.core, /<link[^>]*example\.org/);
  assert.deepEqual(errors, []);
});
