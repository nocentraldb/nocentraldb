// The example of docs/second-account.md, run (NOC-788; Carsten, 2026-12-04,
// NOC-721, option 1): a phone writes a project and a task with a link, a
// reference and rich text under an account of its own, offline; it reads
// them with the guide's `readAll`, pairs a new database into the laptop's
// account and writes them anew with the guide's `writeAnew`. The new
// objects have new ids, their link and reference point at the new
// project, the rich text reads as before, and the relay accepts the new
// space.
//
// The guide's TypeScript blocks are run as written: esbuild strips their
// types, and their imports become the arguments `nc` and `model` of the
// function they are run in. Their lock is the Rust SDK's test lock, with
// the guide's indexes and its rich-text field added, as
// richText.e2e.test.mjs adds a field.
//
// Run as sdk.e2e.test.mjs is: by the task `repo:sdk-browser`, not by
// `pnpm gates`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { transformSync } from "esbuild";
import { snippets } from "../doc-snippets.mjs";
import { build, LOCK, prebuilt, ROOT } from "./build.mjs";
import { launch } from "./engine.mjs";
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

/** The body of the guide's block `file`, as JavaScript without its imports and exports. */
const block = (file) => {
  const guide = readFileSync(join(ROOT, "docs", "second-account.md"), "utf8");
  const found = snippets(guide).find((s) => s.file === file);
  assert.ok(found, `the guide has no block ${file}`);
  const { code } = transformSync(found.code, { loader: "ts", format: "esm" });
  return code
    .replace(/^import .*;$/gm, "")
    .replace(/^export \{[^}]*\};$/gm, "")
    .replace(/^export (?=(async )?function |const )/gm, "");
};

const MODEL = `${block("model.ts")}\nreturn model;`;
const BRING_OVER = `${block("src/bring-over.ts")}\nreturn { readAll, writeAnew };`;

/** The test lock, with the guide's indexes and rich-text field. */
const lock = (() => {
  const base = JSON.parse(readFileSync(LOCK, "utf8"));
  const inSpace = (field) => ({
    equal: 0,
    fields: [{ direction: "asc", field }],
    scope: "space",
    since: 4,
  });
  const { projects, tasks } = base.collections;
  projects.indexes = { ...projects.indexes, inSpace: inSpace("name") };
  tasks.indexes = { ...tasks.indexes, inSpace: inSpace("title") };
  tasks.fields.body = { rule: 1, since: 4, type: "ncdb/richText" };
  return base;
})();

/** A fresh page with the package loaded and the guide's code at hand; a fresh context, so a fresh OPFS. */
const page = async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate(
    ({ MODEL, BRING_OVER }) => {
      window.model = new Function("nc", MODEL)(window.nc);
      window.guide = new Function("nc", "model", BRING_OVER)(
        window.nc,
        window.model,
      );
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
    },
    { MODEL, BRING_OVER },
  );
  return { page: opened, errors };
};

const BODY = "# Plan\n\nShip on **Friday**.\n\n- one\n- two";

test("the guide's example re-creates the second account's objects in the first account, with their references rewritten", async () => {
  // The laptop's account, which the relay admits.
  const { page: laptop, errors: laptopErrors } = await page();
  const invitation = await laptop.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "laptop" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    // The phone, offline, under an account of its own.
    const { page: phone, errors: phoneErrors } = await page();
    const old = await phone.evaluate(
      async ({ lock, BODY }) => {
        const { nc, model } = window;
        const db = await nc.open({ model, lock, name: "notes" });
        const space = await db.spaces.create();
        let project;
        let task;
        await space.write((tx) => {
          project = tx.create(model.projects, { name: "Launch" });
          task = tx.create(model.tasks, {
            title: "Write the plan",
            project,
            customer: project,
            body: nc.richText.fromMarkdown(BODY),
          });
        });
        await db.close();
        return { space: space.id, project, task };
      },
      { lock, BODY },
    );

    // The guide's steps 1 and 2: read, then wait to be paired under a new name.
    const asked = await phone.evaluate(
      async ({ lock, url }) => {
        const { nc, model, guide } = window;
        const old = await nc.open({ model, lock, name: "notes" });
        window.spaces = await guide.readAll(old);
        await old.close();
        window.db = await nc.open({
          model,
          lock,
          relay: url,
          name: "notes-2",
          pairing: "request",
        });
        return String(await window.db.invitation());
      },
      { lock, url: relay.url },
    );
    const answer = await laptop.evaluate(
      async ({ lock, url, asked }) => {
        const { nc, model } = window;
        const db = await nc.open({ model, lock, name: "laptop", relay: url });
        const { answer } = await db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return String(answer);
      },
      { lock, url: relay.url, asked },
    );

    // Steps 3 and 4: write anew, references rewritten.
    const result = await phone.evaluate(
      async ({ answer, old }) => {
        const { nc, model, guide, db, spaces } = window;
        await db.account.completePairing(nc.pairingAnswer(answer));
        const placed = await guide.writeAnew(db, spaces);
        const project = placed.get(`${old.space}/${old.project}`);
        const task = placed.get(`${old.space}/${old.task}`);
        const space = await db.spaces.get(task.space);
        await window.until(
          "the relay confirmed the new space",
          () => db.sync.current().unconfirmed === 0,
        );
        const read = await space.get(model.tasks, task.id);
        return {
          read: spaces.length,
          origin: db.account.origin,
          project,
          task: { ...task, read },
          refused: space.status.current().refused,
        };
      },
      { answer, old },
    );

    assert.equal(result.read, 1, "readAll reads the phone's one space");
    assert.equal(result.origin, "paired");
    assert.notEqual(result.task.space, old.space, "a new space");
    assert.notEqual(result.task.id, old.task, "a new id");
    assert.notEqual(result.project.id, old.project);
    assert.equal(result.project.space, result.task.space);
    const read = result.task.read;
    assert.equal(read.title, "Write the plan");
    assert.equal(read.project, result.project.id, "the link is rewritten");
    assert.deepEqual(
      read.customer,
      { space: result.project.space, id: result.project.id },
      "the reference is rewritten",
    );
    assert.equal(read.body, BODY, "the rich text reads as before");
    assert.deepEqual(result.refused, [], "the relay accepts the new space");
    assert.deepEqual(phoneErrors, []);
    assert.deepEqual(laptopErrors, []);
  } finally {
    relay.stop();
  }
});
