// End to end (NOC-647): two live ncEditors on one note, as two browsers on
// one phone hold it, in the engine SDK_BROWSER_ENGINE names (CI runs
// Chromium, Firefox and WebKit). The page (tiptap/twoEditors.mjs) runs two
// real bindings and two real ncEditors over one fake core. A writes with
// real key input, Enter and an empty line; B's open editor shows it, and
// B then types on and A's editor shows that. Also while B holds an IME
// composition that never ends, as a phone keyboard may: B's pull waits for
// the 2 s cap, is then applied, and B's editor still takes every key. Run
// as sdk.e2e.test.mjs is: by the task `repo:sdk-browser`, not by
// `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { launch } from "./engine.mjs";
import { bundleTwoEditors, TWO_EDITORS_BUNDLE } from "./tiptap/bundle.mjs";

let browser;

before(async () => {
  await bundleTwoEditors();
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
  await tab.addScriptTag({ content: readFileSync(TWO_EDITORS_BUNDLE, "utf8") });
  await tab.waitForFunction(() => window.twoEditors?.ready === true);
  await tab.evaluate(() => {
    window.s = window.twoEditors.setUp();
  });
  return { tab, errors };
};

/** Focuses side `name`'s editor at the end of its document. */
const focus = async (tab, name) => {
  await tab.evaluate((name) => window.s.caretAtEnd(name), name);
  await tab.waitForFunction(
    (name) => window.s.sides[name].editors.at(-1).isFocused,
    name,
  );
};

/** Waits until side `name`'s open editor shows `expected`. */
const shows = (tab, name, expected) =>
  tab.waitForFunction(
    ({ name, expected }) =>
      JSON.stringify(window.s.shown(name)) === JSON.stringify(expected),
    { name, expected },
    { timeout: 5000 },
  );

const typedByA = ["Probieren wir das mal", "", "Und wie geht es weiter?"];

test("B's open editor shows what A types, and B types on", async () => {
  const { tab, errors } = await open();
  await focus(tab, "a");
  await tab.keyboard.press("Enter");
  await tab.keyboard.press("Enter");
  await tab.keyboard.type("Und wie geht es weiter?");
  await shows(tab, "b", typedByA);
  await focus(tab, "b");
  await tab.keyboard.type(" Aha");
  const both = [...typedByA.slice(0, 2), "Und wie geht es weiter? Aha"];
  await shows(tab, "a", both);
  assert.deepEqual(await tab.evaluate(() => window.s.core()), both);
  assert.deepEqual(
    await tab.evaluate(() => [
      window.s.sides.a.editors.length,
      window.s.sides.b.editors.length,
    ]),
    [1, 1],
    "no editor was rebuilt",
  );
  assert.deepEqual(errors, []);
});

test("while B holds a composition that never ends, B's editor shows A's text after the cap and takes every key", async () => {
  const { tab, errors } = await open();
  await focus(tab, "b");
  await tab.evaluate(() =>
    document
      .querySelector("#b .ProseMirror p")
      .dispatchEvent(
        new CompositionEvent("compositionstart", { bubbles: true, data: "" }),
      ),
  );
  await focus(tab, "a");
  await tab.keyboard.press("Enter");
  await tab.keyboard.press("Enter");
  await tab.keyboard.type("Und wie geht es weiter?");
  await shows(tab, "b", typedByA);
  await focus(tab, "b");
  await tab.keyboard.type("xyz");
  const both = [...typedByA.slice(0, 2), "Und wie geht es weiter?xyz"];
  await shows(tab, "b", both);
  // B's write waits for the composition, and for at most 2 s.
  await shows(tab, "a", both);
  assert.equal(
    await tab.evaluate(() => window.s.sides.b.editors.at(-1).isEditable),
    true,
  );
  assert.deepEqual(errors, []);
});
