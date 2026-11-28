// Runs the NOC-555 questions in Chromium, Firefox and WebKit and writes
// results.json. Usage: node run.mjs [runs per size]
import { writeFileSync } from "node:fs";
import { build } from "./build.mjs";
import { caretAtEndOf, open, sleep } from "./lib.mjs";

await build();
const RUNS = Number(process.argv[2] ?? 7);
const results = {};

const waitFor = async (page, fn, arg, ms = 5000) => {
  await page.waitForFunction(fn, arg, { timeout: ms });
};
const rebuilt = (page) =>
  waitFor(page, () => window.spike.s.editors.length >= 2);
const summary = (page) =>
  page.evaluate(() => {
    const s = window.spike.s;
    const at = (what) => s.log.find((l) => l.what === what)?.at;
    const rebuildAt = s.log.filter((l) => l.what === "onEditor")[1]?.at;
    return {
      editors: s.editors.length,
      plain: s.plain(),
      annaEqualsCore: s.annaText() === s.coreText(),
      calloutInCore: s.coreText().includes("<callout"),
      writes: s.writes.map((w) => ({
        clients: w.clients,
        afterRebuild: rebuildAt !== undefined && w.at > rebuildAt,
      })),
      order: s.log
        .filter((l) => !/^on(Transaction|Update|SelectionUpdate)$/.test(l.what))
        .map((l) => l.what),
      benAt: at("benArrives"),
    };
  });
const writtenOnlyByAnna = (r) =>
  r.writes.length > 0 && r.writes.every((w) => w.clients.every((c) => c === 1001));

/** Q1: no keystroke lost. */
const q1 = async (name, entry) => {
  const out = {};
  // a: typed just before the node arrives, not yet written.
  {
    const { browser, page } = await open(name, entry);
    await page.evaluate(() => window.spike.setup(1));
    await caretAtEndOf(page, 0);
    await page.keyboard.type("ABC");
    await page.evaluate(() => window.spike.s.ben());
    await rebuilt(page);
    await sleep(2300);
    const r = await summary(page);
    out.typedJustBefore = {
      pass:
        r.plain.includes("xxABC\n") &&
        r.annaEqualsCore &&
        r.calloutInCore &&
        writtenOnlyByAnna(r) &&
        r.writes.every((w) => w.afterRebuild),
      writes: r.writes,
    };
    await browser.close();
  }
  // b: typed after a pause wrote, and before the rebuild.
  {
    const { browser, page } = await open(name, entry);
    await page.evaluate(() => window.spike.setup(1));
    await caretAtEndOf(page, 0);
    await page.keyboard.type("ABC");
    await sleep(800);
    await page.keyboard.type("DEF");
    await page.evaluate(() => window.spike.s.ben());
    await rebuilt(page);
    await sleep(2300);
    const r = await summary(page);
    out.typedAfterAPauseWrote = {
      pass:
        r.plain.includes("xxABCDEF\n") &&
        r.annaEqualsCore &&
        r.calloutInCore &&
        writtenOnlyByAnna(r) &&
        r.writes.length === 2 &&
        r.writes[1].afterRebuild,
      writes: r.writes,
    };
    await browser.close();
  }
  // c: Anna keeps typing while the node arrives and the editor is rebuilt (100 KB).
  {
    const typed = "abcdefghijklmnopqrstuvwxyz0123456789";
    const tries = [];
    for (let i = 0; i < 10; i++) {
      const { browser, page } = await open(name, entry);
      await page.evaluate(() => window.spike.setup(100));
      await caretAtEndOf(page, 0);
      await page.evaluate((d) => setTimeout(() => window.spike.s.ben(), d), 40 + i * 7);
      await page.keyboard.type(typed, { delay: 4 });
      await sleep(2600);
      const r = await summary(page);
      const line = r.plain.split("\n")[0];
      const got = line.slice(line.indexOf("xxxxxxxxxxxxxxxxxxxx") + 20);
      tries.push({
        got,
        rebuilt: r.editors === 2,
        annaEqualsCore: r.annaEqualsCore,
        calloutInCore: r.calloutInCore,
        onlyAnna: writtenOnlyByAnna(r),
      });
      await browser.close();
    }
    out.typingThroughTheRebuild = {
      pass: tries.every((t) => t.got === typed && t.rebuilt && t.annaEqualsCore && t.calloutInCore && t.onlyAnna),
      tries,
    };
  }
  // d: an IME composition open when the node arrives; e: open longer than 2 s.
  for (const [key, holdMs] of [
    ["imeComposition", 300],
    ["imeCompositionOver2s", 2600],
  ]) {
    for (const kind of [...(name === "chromium" ? ["cdp"] : []), "syntheticCommitThenEnd", "syntheticCommitAndEndInOneTask"]) {
      const { browser, page } = await open(name, entry);
      await page.evaluate(() => window.spike.setup(1));
      await caretAtEndOf(page, 0);
      await page.keyboard.type("x");
      let cdp;
      if (kind === "cdp") {
        cdp = await page.context().newCDPSession(page);
        await cdp.send("Input.imeSetComposition", { text: "か", selectionStart: 1, selectionEnd: 1 });
      } else {
        await page.evaluate(() => {
          window.spike.ime.start();
          window.spike.ime.update("か");
        });
      }
      await page.evaluate(() => window.spike.s.ben());
      await sleep(holdMs);
      const editorsWhileOpen = await page.evaluate(() => window.spike.s.editors.length);
      if (kind === "cdp") {
        await cdp.send("Input.imeSetComposition", { text: "かな", selectionStart: 2, selectionEnd: 2 });
        await cdp.send("Input.insertText", { text: "かな" });
      } else if (kind === "syntheticCommitThenEnd") {
        await page.evaluate(() => window.spike.ime.update("かな"));
        await sleep(50);
        await page.evaluate(() => window.spike.ime.end("かな"));
      } else {
        await page.evaluate(() => {
          window.spike.ime.update("かな");
          window.spike.ime.end("かな");
        });
      }
      await sleep(100);
      await page.keyboard.type("y");
      await sleep(2600);
      const r = await summary(page);
      const line = r.plain.split("\n")[0];
      const got = line.slice(line.indexOf("xxxxxxxxxxxxxxxxxxxx") + 20);
      out[`${key}_${kind}`] = {
        pass: got === "xかなy" && r.editors === 2 && r.annaEqualsCore && r.calloutInCore && writtenOnlyByAnna(r),
        got,
        editorsWhileOpen,
        editors: r.editors,
        order: r.order.filter((w) => /composition|content|benArrives|onEditor|onDestroy/.test(w)).slice(1),
      };
      await browser.close();
    }
  }
  return out;
};

/** Q2: how long editing pauses, from Ben's node arriving to the new editor taking input. */
const q2 = async (name, entry) => {
  const out = {};
  for (const kb of [1, 10, 100]) {
    const runs = [];
    for (let i = 0; i < RUNS; i++) {
      const { browser, page } = await open(name, entry);
      await page.evaluate((kb) => window.spike.setup(kb), kb);
      const size = await page.evaluate(() => ({
        text: window.spike.s.plain().length,
        state: window.spike.Y.encodeStateAsUpdate(window.spike.s.body.doc).length,
      }));
      await caretAtEndOf(page, 0);
      await page.keyboard.type("a");
      await page.evaluate(() => window.spike.s.ben());
      await rebuilt(page);
      await page.keyboard.type("Z");
      await sleep(50);
      const t = await page.evaluate(() => {
        const s = window.spike.s;
        const at = (what, n = 0) => s.log.filter((l) => l.what === what)[n]?.at;
        const ben = at("benArrives");
        const ready = s.log.filter((l) => l.what === "onEditor")[1];
        return {
          toContentError: at("contentError") - ben,
          toNewEditor: ready.at - ben,
          toFrame: at("frameAfterRebuild") - ben,
          editableAndFocused: ready.editable && ready.focused,
          keyLanded: s.plain().split("\n")[0].endsWith("aZ"),
        };
      });
      runs.push({ ...t, size });
      await browser.close();
    }
    const stat = (k) => {
      const v = runs.map((r) => r[k]).sort((a, b) => a - b);
      return { median: v[Math.floor(v.length / 2)], max: v[v.length - 1] };
    };
    out[`${kb}KB`] = {
      size: runs[0].size,
      toContentError: stat("toContentError"),
      toNewEditor: stat("toNewEditor"),
      toFrame: stat("toFrame"),
      allEditableAndFocused: runs.every((r) => r.editableAndFocused),
      keyLandedEveryRun: runs.every((r) => r.keyLanded),
    };
  }
  return out;
};

/** Q3: undo, selection and focus after the rebuild. */
const q3 = async (name, entry) => {
  const { browser, page } = await open(name, entry);
  await page.evaluate(() => window.spike.setup(1));
  await caretAtEndOf(page, 0);
  await page.keyboard.type("AAA");
  await sleep(800);
  await page.keyboard.down("Shift");
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowLeft");
  await page.keyboard.up("Shift");
  const before = await page.evaluate(() => {
    const { from, to, anchor, head } = window.spike.s.held.state.selection;
    return { from, to, anchor, head };
  });
  await page.evaluate(() => window.spike.s.ben());
  await rebuilt(page);
  const after = await page.evaluate(() => {
    const s = window.spike.s;
    const { from, to, anchor, head } = s.held.state.selection;
    return {
      from,
      to,
      anchor,
      head,
      focused: s.element.contains(document.activeElement),
      domSelectionInEditor: s.element.contains(document.getSelection().anchorNode),
    };
  });
  await page.keyboard.press("End");
  await page.keyboard.type("BBB");
  await sleep(800);
  const line = () => page.evaluate(() => window.spike.s.plain().split("\n")[0].slice(-8));
  const afterTyping = await line();
  await page.keyboard.press("Control+z");
  const undo1 = await line();
  await page.keyboard.press("Control+z");
  const undo2 = await line();
  await sleep(2600);
  const r = await summary(page);
  await browser.close();
  return {
    selection: {
      pass: JSON.stringify(before) === JSON.stringify({ from: after.from, to: after.to, anchor: after.anchor, head: after.head }),
      before,
      after,
    },
    focus: { pass: after.focused && after.domSelectionInEditor },
    undo: {
      pass:
        afterTyping.endsWith("xxAAABBB") &&
        undo1.endsWith("xxAAA") &&
        undo2.endsWith("xxxx") &&
        r.calloutInCore &&
        r.annaEqualsCore &&
        writtenOnlyByAnna(r),
      afterTyping,
      undo1,
      undo2,
      calloutKept: r.calloutInCore,
    },
  };
};

/** Q4: app code, without React and with React; what a destroyed editor does. */
const q4 = async (name, entry) => {
  const out = {};
  {
    const { browser, page } = await open(name, entry);
    await page.evaluate(() => window.spike.setup(1));
    await caretAtEndOf(page, 0);
    await page.evaluate(() => window.spike.s.ben());
    await rebuilt(page);
    out.betweenDestroyAndOnEditor = await page.evaluate(() => {
      const s = window.spike.s;
      const i = s.log.findIndex((l) => l.what === "onDestroy");
      const j = s.log.findIndex((l, k) => k > i && l.what === "onEditor");
      return s.log
        .slice(i, j + 1)
        .map((l) => `${l.what}${l.heldDestroyed ? " (app holds the destroyed editor)" : ""}`);
    });
    out.oldEditorUse = await page.evaluate(() => {
      const s = window.spike.s;
      const old = s.editors[0];
      const doc = () => s.annaText();
      const calls = {
        getHTML: () => old.getHTML(),
        getText: () => old.getText(),
        "commands.insertContent": () => old.commands.insertContent("OLD"),
        "chain().focus().insertContent().run()": () => old.chain().focus().insertContent("OLD").run(),
        isActive: () => old.isActive("bold"),
        "commands.undo": () => old.commands.undo(),
        setEditable: () => old.setEditable(true),
        "state.doc.textContent.length": () => old.state.doc.textContent.length,
      };
      const res = {};
      for (const [k, f] of Object.entries(calls)) {
        const before = doc();
        try {
          const v = f();
          res[k] = `returns ${typeof v === "string" ? `a string of ${v.length}` : JSON.stringify(v)}`;
        } catch (e) {
          res[k] = `throws ${e.constructor.name}: ${e.message}`;
        }
        if (doc() !== before) res[k] += "; CHANGED the Y.Doc";
      }
      res.isDestroyed = old.isDestroyed;
      return res;
    });
    await browser.close();
  }
  {
    const { browser, page, errors } = await open(name, "react");
    await page.waitForFunction(() => window.spike.editors.length > 0);
    await page.click("#editor .ProseMirror");
    await page.keyboard.press("End");
    await page.keyboard.type("r");
    await page.evaluate(() => window.spike.ben());
    await page.waitForFunction(() => window.spike.editors.length >= 3, null, { timeout: 5000 });
    await sleep(50);
    await page.keyboard.type("s");
    await page.click("#bold");
    await page.keyboard.type("t");
    await page.keyboard.press("F2");
    await sleep(2600);
    out.react = await page.evaluate(() => {
      const w = window.spike;
      const current = w.editors[w.editors.length - 1];
      return {
        strictModeMounts: w.mounts,
        editorsHandedOver: w.editors.length,
        rendersWithADestroyedEditor: w.renders.filter((r) => r.destroyed).length,
        renders: w.renders.length,
        currentEditorText: current.getText().split("\n")[0].slice(-6),
        boldAppliedInNewEditor: current.getHTML().includes("<strong>t</strong>"),
        staleHandler: w.stale,
        f2InDoc: w.annaText().includes("[F2]"),
        annaEqualsCore: w.annaText() === w.coreText(),
        calloutInCore: w.coreText().includes("<callout"),
      };
    });
    out.react.pageErrors = errors;
    await browser.close();
  }
  return out;
};

const only = process.argv[3]?.split(",");
for (const name of (process.env.BROWSERS ?? "chromium,firefox,webkit").split(",")) {
  const { browser } = await open(name);
  const version = browser.version();
  await browser.close();
  console.error(`${name} ${version}`);
  results[name] = { version };
  for (const entry of ["page", "patched"]) {
    results[name][entry] = {};
    for (const [k, f] of Object.entries({ q1, q2, q3, q4 })) {
      if (only && !only.includes(k)) continue;
      // Q4 runs on the current ncEditor only.
      if (entry === "patched" && k === "q4") continue;
      try {
        results[name][entry][k] = await f(name, entry);
      } catch (e) {
        results[name][entry][k] = { error: String(e).slice(0, 500) };
      }
      console.error(`  ${entry} ${k} done`);
    }
  }
}
writeFileSync(process.env.OUT ?? "results.json", JSON.stringify(results, null, 2));
console.log(JSON.stringify(results, null, 2));
