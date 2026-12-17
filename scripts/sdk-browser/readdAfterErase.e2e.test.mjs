// Adding a removed member again after a provisional erasure in between, in
// the browser (NOC-960, reported by nexflow.it against 0.5.0-beta.1; RFC
// 0008, "Membership entry", "A re-grant", and "A provisional erasure in a
// space with one account"). The performer adds the helper, of a second
// account, as a writer, and removes it, so the space has one account
// again. It erases Anna with its own sign-off, which is provisional, and
// adds the helper again with the same invitation. The re-add rotates to a
// fresh generation, which leaves the erased person's key out (Carsten,
// 2026-12-13, NOC-962; NOC-974), and the relay accepts every change it
// writes: the space reports no refused change. The helper reads a person
// written after the re-add, but reads Anna's name unset.
//
// The model is erase/model.ts, with its lock beside it, as
// erase.e2e.test.mjs uses it. The relay lets the performer's account
// create spaces (`--allow-invitation`).
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it, in each
// engine.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { build, prebuilt, ROOT } from "./build.mjs";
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

const lock = JSON.parse(
  readFileSync(
    join(ROOT, "scripts", "sdk-browser", "erase", "model.lock.json"),
    "utf8",
  ),
);

/** erase/model.ts, as an app declares it. */
const MODEL = `nc.model({
  people: nc.collection({ name: nc.string().personal({ person: "self" }) }),
})`;

/** A fresh page with the package loaded, `window.model` and `window.until` set; a fresh context, so a fresh OPFS. */
const page = async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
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
  }, MODEL);
  return { page: opened, errors };
};

test("a removed member is added again after a provisional erasure, and the relay refuses nothing", async () => {
  const { page: performer, errors } = await page();
  const { page: helper, errors: helperErrors } = await page();
  // The performer's invitation, for the relay to let its account create spaces.
  const invitation = await performer.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "performer" });
    const text = String(await db.invitation());
    await db.close();
    return text;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const helperInvitation = await helper.evaluate(
      async ({ lock, url }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "helper", relay: url });
        return String(await window.db.invitation());
      },
      { lock, url: relay.url },
    );
    const result = await performer.evaluate(
      async ({ lock, url, helperInvitation }) => {
        const { nc, model } = window;
        const db = await nc.open({
          model,
          lock,
          name: "performer",
          relay: url,
        });
        const confirmed = (what) =>
          window.until(what, () => db.sync.current().unconfirmed === 0);
        const space = await db.spaces.create();
        const invitation = nc.invitation(helperInvitation);
        const fingerprint = await space.members
          .add(invitation, { role: "writer" })
          .catch((error) => error.fingerprint);
        await space.members.add(invitation, { role: "writer", fingerprint });
        const { ids } = await space.create(model.people, {
          name: "Anna Schmidt",
        });
        await confirmed("the relay confirmed the add");
        const helperId = (await space.members.list()).find(
          (member) => !member.self,
        ).id;
        await space.members.remove(helperId);
        await confirmed("the relay confirmed the removal");

        const read = await space.get(model.people, ids[0]);
        const request = await db.erasureRequest(read);
        const { signOffs } = await db.account.signOff(request);
        const erased = await db.erase(request, signOffs);
        await confirmed("the relay confirmed the shred");

        const added = await space.members.add(invitation, {
          role: "writer",
          fingerprint,
        });
        await confirmed("the relay answered the re-add");
        const after = await space.create(model.people, {
          name: "after the re-add",
        });
        await confirmed("the relay confirmed the write after the re-add");
        const helperAgain = (await space.members.list()).find(
          (member) => member.id === helperId,
        );
        return {
          provisional: erased.shreds.map((shred) => shred.provisional),
          notice: added.notice.code,
          role: helperAgain?.role ?? null,
          refused: space.status.current().refused,
          space: space.id,
          anna: ids[0],
          after: after.ids[0],
        };
      },
      { lock, url: relay.url, helperInvitation },
    );
    assert.deepEqual(result.provisional, [true], "the space has one account");
    assert.equal(result.notice, "memberAdded");
    assert.equal(result.role, "writer");
    assert.deepEqual(result.refused, []);

    // The helper reads the person written after the re-add, once it holds
    // her key, but never reads Anna's name.
    const onHelper = await helper.evaluate(
      async ({ space, anna, after }) => {
        const { db, model, until } = window;
        const project = await until("the helper holds the space", () =>
          db.spaces.get(space).catch(() => null),
        );
        const name = await until("the helper reads what follows", async () => {
          const read = await project.get(model.people, after);
          return read?.name ?? null;
        });
        const read = await project.get(model.people, anna);
        return {
          name,
          anna: read === undefined ? "missing" : (read.name ?? null),
        };
      },
      { space: result.space, anna: result.anna, after: result.after },
    );
    assert.equal(onHelper.name, "after the re-add");
    assert.equal(onHelper.anna, null, "Anna's name reads unset");
    assert.deepEqual(errors, []);
    assert.deepEqual(helperErrors, []);
  } finally {
    relay.stop();
  }
});
