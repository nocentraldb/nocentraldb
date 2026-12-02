// Measures a second device's catch-up on rich-text edits after a reopen
// (NOC-755), the case a consumer measured: two devices of one account, each
// the TypeScript SDK in a normal window on a fresh profile (engine.mjs),
// share `notes` notes across two spaces through the local relay. Each note
// has a title and a rich-text body. The second device holds every note,
// then closes its database. The first device writes `rounds` edits to each
// body through the binding, one change each. A round inserts a
// paragraph, and every third round retypes the first paragraph instead
// (a delete and an insert in one change). The second device then opens
// its database afresh with `nc.open`.
//
// From just before that open, it times three phases: the open resolves;
// every space has pulled to the relay's head and folded it
// (`initialSyncComplete`, nothing `behind`); and a binding on every body
// shows that note's last paragraphs. The pairing follows
// catchUp.mjs, the page and the lock richTextTwoDevices.e2e.test.mjs.
import { readFileSync } from "node:fs";
import { LOCK } from "./build.mjs";
import { routeModules, yjsModules } from "./importMap.mjs";
import { startRelay } from "./relay.mjs";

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

/** A window on the rich-text page, with the model and helpers. */
const device = async (browser, server) => {
  const tab = await (await browser.newContext()).newPage();
  const errors = [];
  tab.on("pageerror", (error) => errors.push(error));
  await tab.route(`${server.url}/catch-up.html`, (route) =>
    route.fulfill({ body: html, contentType: "text/html; charset=utf-8" }),
  );
  await routeModules(tab, server.url);
  await tab.goto(`${server.url}/catch-up.html`);
  await tab.waitForFunction(() => window.ready === true);
  await tab.evaluate((MODEL) => {
    const { nc, Y } = window;
    window.model = new Function("nc", `return ${MODEL}`)(nc);
    /** Resolves to the first truthy result of `check`, polled every `every` ms. */
    window.until = async (what, check, every = 20) => {
      const start = Date.now();
      for (;;) {
        const value = await check();
        if (value) return value;
        if (Date.now() - start > 30 * 60_000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, every));
      }
    };
    /** The paragraphs of a binding's document, as text. */
    window.paragraphs = (body) =>
      body.doc
        .getXmlFragment("default")
        .toArray()
        .map((block) => block.toArray().map(String).join(""));
    /** Appends a paragraph holding `text` to a binding's document. */
    window.append = (body, text) => {
      const root = body.doc.getXmlFragment("default");
      const paragraph = new Y.XmlElement("paragraph");
      paragraph.insert(0, [new Y.XmlText(text)]);
      root.insert(root.length, [paragraph]);
    };
    /** Replaces the text of a binding's first paragraph. */
    window.retype = (body, text) => {
      const t = body.doc.getXmlFragment("default").get(0).get(0);
      body.doc.transact(() => {
        t.delete(0, t.length);
        t.insert(0, text);
      });
    };
  }, MODEL);
  return { tab, errors };
};

/** The paragraphs note `i` holds after `rounds` rounds of edits. */
const expected = (i, rounds) => {
  const paragraphs = [`Note ${i}`];
  for (let r = 1; r <= rounds; r++) {
    if (r % 3 === 0) paragraphs[0] = `Note ${i}, round ${r}`;
    else paragraphs.push(`Round ${r} of note ${i}`);
  }
  return paragraphs;
};

/**
 * Runs one catch-up of `notes` notes with `rounds` edits each in
 * `browser`. Resolves to the milliseconds from the start of the second
 * device's `nc.open` until it resolved (`openMs`), until every space had
 * pulled and folded to the relay's head (`foldedMs`), and until a binding
 * on every body showed its edits (`boundMs`); the number of changes
 * caught up; and the page errors of both windows.
 */
export const catchUpRichText = async ({ browser, server, notes, rounds }) => {
  const { tab: laptop, errors } = await device(browser, server);
  const invitation = await laptop.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "laptop" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const { tab: phone, errors: phoneErrors } = await device(browser, server);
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
    // The laptop creates the notes, half in each of two spaces, each
    // with its first paragraph, and pairs the phone.
    const made = await laptop.evaluate(
      async ({ lock, url, asked, notes }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "laptop", relay: url });
        window.spaces = [
          await window.db.spaces.create(),
          await window.db.spaces.create(),
        ];
        window.notes = [];
        for (let i = 0; i < notes; i++) {
          const space = window.spaces[i % 2];
          const { ids } = await space.create(model.tasks, {
            title: `Note ${i}`,
          });
          const body = await space.richText(model.tasks, ids[0], "body");
          window.append(body, `Note ${i}`);
          await body.hidden();
          await body.close();
          window.notes.push({ space: i % 2, id: ids[0] });
        }
        const { answer } = await window.db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return {
          answer: String(answer),
          spaces: window.spaces.map((space) => space.id),
          notes: window.notes,
        };
      },
      { lock, url: relay.url, asked, notes },
    );
    // The phone holds every note, then closes its database.
    await phone.evaluate(async ({ answer, spaces, notes }) => {
      const { nc, model, db } = window;
      await db.account.completePairing(nc.pairingAnswer(answer));
      const held = [];
      for (const id of spaces) {
        held.push(
          await window.until("the phone holds the space", () =>
            db.spaces.get(id).catch(() => null),
          ),
        );
      }
      for (const note of notes) {
        await window.until("the phone holds the note", () =>
          held[note.space].get(model.tasks, note.id),
        );
      }
      await db.close();
    }, made);

    // The laptop edits every body, one change an edit, until the relay
    // holds them all.
    await laptop.evaluate(async (rounds) => {
      const { model, spaces, notes, db } = window;
      for (const [i, note] of notes.entries()) {
        const body = await spaces[note.space].richText(
          model.tasks,
          note.id,
          "body",
        );
        for (let r = 1; r <= rounds; r++) {
          if (r % 3 === 0) window.retype(body, `Note ${i}, round ${r}`);
          else window.append(body, `Round ${r} of note ${i}`);
          await body.hidden();
        }
        await body.close();
      }
      await window.until(
        "the relay holds every edit",
        () => db.sync.current().unconfirmed === 0,
        200,
      );
    }, rounds);

    const want = made.notes.map((_, i) => expected(i, rounds));
    const timing = await phone.evaluate(
      async ({ lock, url, spaces, notes, want }) => {
        const { nc, model } = window;
        const start = performance.now();
        const db = await nc.open({ model, lock, name: "phone", relay: url });
        const openMs = performance.now() - start;
        const held = [];
        for (const id of spaces) held.push(await db.spaces.get(id));
        await window.until("every space is folded to the head", () =>
          held.every((space) => {
            const status = space.status.current();
            return status.initialSyncComplete && status.behind === 0;
          }),
        );
        const foldedMs = performance.now() - start;
        const bodies = [];
        for (const note of notes) {
          bodies.push(
            await held[note.space].richText(model.tasks, note.id, "body"),
          );
        }
        await window.until("every binding shows its edits", () =>
          bodies.every(
            (body, i) =>
              JSON.stringify(window.paragraphs(body)) ===
              JSON.stringify(want[i]),
          ),
        );
        const boundMs = performance.now() - start;
        for (const body of bodies) await body.close();
        await db.close();
        return { openMs, foldedMs, boundMs };
      },
      { lock, url: relay.url, spaces: made.spaces, notes: made.notes, want },
    );
    return {
      ...timing,
      changes: notes * rounds,
      errors: [...errors, ...phoneErrors],
    };
  } finally {
    relay.stop();
  }
};
