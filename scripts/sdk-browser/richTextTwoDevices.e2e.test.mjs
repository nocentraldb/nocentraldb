// Two devices of one account edit one note's rich-text body at once and
// sync both ways through the local relay (NOC-647), in the browser. A
// laptop writes two paragraphs; the phone, paired into the laptop's
// account, opens a binding on the same body. Each round, both pause
// syncing, edit their own binding (insert paragraphs, empty one, replace
// the text of another), let the binding write, and sync again. Both
// bindings then show the same document with every paragraph of both
// edits, and a read of the note on each device gives Markdown that holds
// every paragraph's text. The pairing follows account.e2e.test.mjs, the
// page and the lock richText.e2e.test.mjs.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
import { routeModules, yjsModules } from "./importMap.mjs";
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

/** The test lock, with a rich-text `body` on tasks and its vocabulary. */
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

/** A fresh device: a page in a fresh context, so a fresh OPFS, with helpers. */
const device = async () => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  tab.on("console", (message) => {
    if (message.text().includes("Changed the client-id")) {
      errors.push(message.text());
    }
  });
  await tab.route(`${server.url}/two-devices.html`, (route) =>
    route.fulfill({ body: html, contentType: "text/html; charset=utf-8" }),
  );
  await routeModules(tab, server.url);
  await tab.goto(`${server.url}/two-devices.html`);
  await tab.waitForFunction(() => window.ready === true);
  await tab.evaluate((MODEL) => {
    const { nc, Y } = window;
    window.model = new Function("nc", `return ${MODEL}`)(nc);
    /** Polls `check` until it gives a value, for up to 20 seconds. */
    window.until = async (what, check) => {
      const start = Date.now();
      for (;;) {
        const got = await check();
        if (got) return got;
        if (Date.now() - start > 20000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    };
    const root = () => window.body.doc.getXmlFragment("default");
    /** The binding's paragraphs, as text. */
    window.paragraphs = () =>
      root()
        .toArray()
        .map((block) => block.toArray().map(String).join(""));
    /** Inserts a paragraph holding `text` at block `at`. */
    window.insert = (at, text) => {
      const paragraph = new Y.XmlElement("paragraph");
      paragraph.insert(0, [new Y.XmlText(text)]);
      root().insert(at, [paragraph]);
    };
    /** Replaces block `at`'s text with `text`, or empties it. */
    window.replace = (at, text) => {
      const t = root().get(at).get(0);
      window.body.doc.transact(() => {
        t.delete(0, t.length);
        if (text) t.insert(0, text);
      });
    };
    /** Writes the binding's edits at once, as when the page is hidden. */
    window.written = () => window.body.hidden();
  }, MODEL);
  return { tab, errors };
};

test("two devices that insert, empty and replace paragraphs at once converge on every paragraph", async () => {
  const { tab: laptop, errors } = await device();
  const invitation = await laptop.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "laptop" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const { tab: phone, errors: phoneErrors } = await device();
    const asked = await phone.evaluate(
      async ({ lock, url }) => {
        const { nc, model } = window;
        window.db = await nc.open({
          model,
          lock,
          name: "phone",
          pairing: "request",
          relay: url,
        });
        return String(await window.db.invitation());
      },
      { lock, url: relay.url },
    );
    const paired = await laptop.evaluate(
      async ({ lock, url, asked }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "laptop", relay: url });
        window.space = await window.db.spaces.create();
        const { ids } = await window.space.create(model.tasks, {
          title: "Note",
        });
        window.note = ids[0];
        window.body = await window.space.richText(model.tasks, ids[0], "body");
        window.insert(0, "Probieren wir das mal");
        window.insert(1, "Und wie geht es weiter?");
        await window.written();
        const { answer } = await window.db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return {
          answer: String(answer),
          space: window.space.id,
          note: window.note,
        };
      },
      { lock, url: relay.url, asked },
    );
    await phone.evaluate(async ({ answer, space, note }) => {
      const { nc, model } = window;
      await window.db.account.completePairing(nc.pairingAnswer(answer));
      window.space = await window.until("the phone holds the space", () =>
        window.db.spaces.get(space).catch(() => null),
      );
      window.note = note;
      await window.until("the phone reads the note", () =>
        window.space.get(model.tasks, note),
      );
      window.body = await window.space.richText(model.tasks, note, "body");
      await window.until(
        "the phone's binding shows both paragraphs",
        () => window.paragraphs().length === 2,
      );
    }, paired);

    /** Both pause, run their edits, write, resume, and converge on `expected`. */
    const round = async (onLaptop, onPhone, expected) => {
      for (const tab of [laptop, phone]) {
        await tab.evaluate(() => window.db.sync.pause());
      }
      for (const [tab, edits] of [
        [laptop, onLaptop],
        [phone, onPhone],
      ]) {
        await tab.evaluate(async (edits) => {
          // Each edit is a change of its own.
          for (const [kind, at, text] of edits) {
            window[kind](at, text);
            await window.written();
          }
        }, edits);
      }
      // The edits were made at once: neither device has the other's yet.
      for (const tab of [laptop, phone]) {
        const alone = await tab.evaluate(() => window.paragraphs());
        assert.notDeepEqual(alone, expected, "the devices edited at once");
      }
      for (const tab of [laptop, phone]) {
        await tab.evaluate(() => window.db.sync.resume());
      }
      const seen = [];
      for (const tab of [laptop, phone]) {
        seen.push(
          await tab.evaluate(async (expected) => {
            const want = JSON.stringify(expected);
            await window.until(
              `the binding shows ${want}`,
              () => JSON.stringify(window.paragraphs()) === want,
            );
            const markdown = await window.until(
              "the read holds every paragraph",
              async () => {
                const { body } = await window.space.get(
                  window.model.tasks,
                  window.note,
                );
                let rest = body ?? "";
                for (const text of expected.filter((t) => t !== "")) {
                  const at = rest.indexOf(text);
                  if (at < 0) return null;
                  rest = rest.slice(at + text.length);
                }
                return body;
              },
            );
            return { paragraphs: window.paragraphs(), markdown };
          }, expected),
        );
      }
      assert.deepEqual(seen[0].paragraphs, expected);
      assert.deepEqual(seen[1], seen[0], "both devices read the same");
    };

    // Round 1: the laptop inserts an empty paragraph between the two; the
    // phone replaces the second's text and appends a paragraph.
    await round(
      [["insert", 1, ""]],
      [
        ["replace", 1, "Aha oder?"],
        ["insert", 2, "Ende"],
      ],
      ["Probieren wir das mal", "", "Aha oder?", "Ende"],
    );
    // Round 2: the laptop types into the empty paragraph and empties the
    // first; the phone inserts one before the empty one and replaces the
    // text of "Aha oder?".
    await round(
      [
        ["replace", 1, "Neu"],
        ["replace", 0, ""],
      ],
      [
        ["insert", 1, "Zwischen"],
        ["replace", 3, "Aha, und weiter?"],
      ],
      ["", "Zwischen", "Neu", "Aha, und weiter?", "Ende"],
    );
    // Round 3: as the others, each device writing two changes before it
    // hears of the other's.
    await round(
      [
        ["replace", 0, "Wieder da"],
        ["insert", 5, "Schluss"],
      ],
      [
        ["replace", 4, ""],
        ["insert", 2, "Dazu"],
      ],
      [
        "Wieder da",
        "Zwischen",
        "Dazu",
        "Neu",
        "Aha, und weiter?",
        "",
        "Schluss",
      ],
    );
    for (const tab of [laptop, phone]) {
      await tab.evaluate(async () => {
        await window.body.close();
        await window.db.close();
      });
    }
    assert.deepEqual(errors, []);
    assert.deepEqual(phoneErrors, []);
  } finally {
    relay.stop();
  }
});
