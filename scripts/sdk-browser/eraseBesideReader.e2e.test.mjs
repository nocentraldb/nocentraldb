// Which accounts count against "a space with one account" in the browser
// (RFC 0008, "Roles and rights" and "A provisional erasure in a space with
// one account"; Carsten, 2026-12-13, NOC-958): an account other than the
// performer's counts only if one of its members could sign off the
// erasure. The TypeScript SDK's `db.account.signOff` and `db.erase`, as an
// app uses them.
//
// The first test adds a reader of a second account: the performer's own
// account still signs off, and the erasure is provisional. The second adds
// an admin of a second account: the performer's own account signs nothing
// off, and the space is in `notSigned`.
//
// The model is erase/model.ts, with its lock beside it, as in
// erase.e2e.test.mjs. Not part of `pnpm gates`, which runs without
// browsers: the task `repo:sdk-browser` and the workflow browser-view.yml
// run it, in each engine.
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

/** A fresh page with the package loaded and `window.model` set; a fresh context, so a fresh OPFS. */
const page = async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
  }, MODEL);
  return { page: opened, errors };
};

/**
 * The performer's space with Anna, a member of a second account added with
 * `role`; the performer signs off its own request and erases with what it
 * signed. What the sign-off and the erasure gave.
 */
const eraseBeside = async (role) => {
  const { page: performer, errors } = await page();
  const { page: other, errors: otherErrors } = await page();
  const invitation = await performer.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "performer" });
    const text = String(await db.invitation());
    await db.close();
    return text;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const otherInvitation = await other.evaluate(
      async ({ lock, url }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "other", relay: url });
        return String(await window.db.invitation());
      },
      { lock, url: relay.url },
    );
    const result = await performer.evaluate(
      async ({ lock, url, otherInvitation, role }) => {
        const { nc, model } = window;
        const db = await nc.open({
          model,
          lock,
          name: "performer",
          relay: url,
        });
        const space = await db.spaces.create();
        const invitation = nc.invitation(otherInvitation);
        const fingerprint = await space.members
          .add(invitation, { role })
          .catch((error) => error.fingerprint);
        await space.members.add(invitation, { role, fingerprint });
        const { ids } = await space.create(model.people, {
          name: "Anna Schmidt",
        });
        const read = await space.get(model.people, ids[0]);
        const request = await db.erasureRequest(read);
        const { signOffs, notSigned } = await db.account.signOff(request);
        const erased =
          notSigned.length === 0 ? await db.erase(request, signOffs) : null;
        const name = (await space.get(model.people, ids[0])).name ?? null;
        await db.close();
        return {
          notSigned: notSigned.map((id) => id === space.id),
          provisional: erased?.shreds.map((shred) => shred.provisional) ?? [],
          name,
        };
      },
      { lock, url: relay.url, otherInvitation, role },
    );
    assert.deepEqual(errors, []);
    assert.deepEqual(otherErrors, []);
    return result;
  } finally {
    relay.stop();
  }
};

test("beside a reader of another account, the performer's own account signs off and the erasure is provisional", async () => {
  assert.deepEqual(await eraseBeside("reader"), {
    notSigned: [],
    provisional: [true],
    name: null,
  });
});

test("beside an admin of another account, the performer's own account signs nothing off", async () => {
  assert.deepEqual(await eraseBeside("admin"), {
    notSigned: [true],
    provisional: [],
    name: "Anna Schmidt",
  });
});
