// End to end (NOC-626, NOC-627, from the spike on NOC-555): ncEditor's
// rebuild when a node its editor lacks arrives, and the binding's 2 s cap
// on a composition, in the engine SDK_BROWSER_ENGINE names (Chromium,
// Firefox or WebKit; CI runs all three), where the timing of tasks,
// microtasks and ProseMirror's DOM reads is the browser's own. The test of
// the cap needs a real IME and runs in Chromium only. The
// page (tiptap/rebuild.mjs) runs the real binding and the real ncEditor
// over a fake core, so it needs no build of the SDK. Run as sdk.e2e.test.mjs
// is: by the task `repo:sdk-browser`, not by `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { engine, launch } from "./engine.mjs";
import { bundleRebuild, REBUILD_BUNDLE } from "./tiptap/bundle.mjs";

let browser;

before(async () => {
  await bundleRebuild();
  browser = await launch();
});

after(async () => {
  await browser?.close();
});

const open = async () => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(String(error)));
  await tab.setContent('<!doctype html><meta charset="utf-8"><body></body>');
  await tab.addScriptTag({ content: readFileSync(REBUILD_BUNDLE, "utf8") });
  await tab.waitForFunction(() => window.rebuild?.ready === true);
  await tab.evaluate(() => {
    window.s = window.rebuild.setUp();
    window.s.caretAtEnd();
  });
  return { tab, errors };
};

const rebuilt = (tab) =>
  tab.waitForFunction(() => window.s.editors.length === 2, null, {
    timeout: 5000,
  });

test("a key pressed in the task after the node arrived lands in the new editor", async () => {
  const { tab, errors } = await open();
  await tab.keyboard.type("A");
  await tab.evaluate(() => {
    const { body, ben } = window.s;
    // The key's task is queued as the pull starts, before the content error
    // the pull raises: the browser runs it before any task the error queues.
    const once = (tr) => {
      if (tr.local) return;
      body.doc.off("beforeTransaction", once);
      setTimeout(() => document.execCommand("insertText", false, "k"));
    };
    body.doc.on("beforeTransaction", once);
    ben();
  });
  await rebuilt(tab);
  await tab.waitForTimeout(50);
  assert.equal(await tab.evaluate(() => window.s.first()), "HelloAk");
  assert.deepEqual(errors, []);
});

test("an IME that commits in the same task as compositionend keeps its last text", async () => {
  const { tab, errors } = await open();
  await tab.keyboard.type("x");
  await tab.evaluate(() => {
    window.rebuild.ime.start();
    window.rebuild.ime.update("か");
  });
  // Ben's node arrives while the composition is open: the pull waits.
  await tab.evaluate(() => window.s.ben());
  await tab.waitForTimeout(50);
  assert.equal(await tab.evaluate(() => window.s.editors.length), 1);
  await tab.evaluate(() => {
    window.rebuild.ime.update("かな");
    window.rebuild.ime.end("かな");
  });
  await rebuilt(tab);
  await tab.keyboard.type("y");
  await tab.waitForTimeout(50);
  assert.equal(await tab.evaluate(() => window.s.first()), "Helloxかなy");
  assert.deepEqual(errors, []);
});

// NOC-627: the real IME that Chromium's DevTools protocol drives; Firefox
// and WebKit have none in Playwright, and a synthetic one does not end its
// composition when the editor turns non-editable, as a real one does.
test("a composition open past the 2 s cap is not ended by a node the editor lacks, and its text is not doubled", {
  skip: engine !== "chromium" && "a real IME only in Chromium",
}, async () => {
  const { tab, errors } = await open();
  await tab.keyboard.type("x");
  const cdp = await tab.context().newCDPSession(tab);
  await cdp.send("Input.imeSetComposition", {
    text: "か",
    selectionStart: 1,
    selectionEnd: 1,
  });
  await tab.evaluate(() => window.s.ben());
  await tab.waitForTimeout(2300);
  assert.equal(await tab.evaluate(() => window.s.editors.length), 1);
  await cdp.send("Input.imeSetComposition", {
    text: "かな",
    selectionStart: 2,
    selectionEnd: 2,
  });
  await cdp.send("Input.insertText", { text: "かな" });
  await rebuilt(tab);
  await tab.keyboard.type("y");
  await tab.waitForTimeout(50);
  assert.equal(await tab.evaluate(() => window.s.first()), "Helloxかなy");
  assert.deepEqual(errors, []);
});
