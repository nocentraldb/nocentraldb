// The account's devices follow each other into its spaces in the
// browser through the local relay (RFC 0010, "Which spaces a new device
// joins"; NOC-979): after the laptop paired the phone, a space the laptop
// creates reaches the phone in `db.spaces.list()` without app code, and
// a space the phone creates reaches the laptop.
//
// The relay lets the laptop's account create spaces
// (`--allow-invitation`), as account.e2e.test.mjs does.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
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

const lock = JSON.parse(readFileSync(LOCK, "utf8"));

/** The test lock's tasks, as an app declares them. */
const MODEL = `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      estimate: nc.float(),
      urgent: nc.boolean(),
      tags: nc.set(nc.string()),
    },
    {
      indexes: {
        byPriority: nc.index(["priority"]),
        byStatusPriority: nc.index(["status", "priority"], { equal: 1 }),
        open: nc.index(["status", "priority"], { equal: 1, scope: "space" }),
      },
    },
  ),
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

test("a space one device of the account creates after pairing reaches the other", async () => {
  const { page: laptop, errors } = await page();
  const invitation = await laptop.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "laptop" });
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  try {
    const { page: phone, errors: phoneErrors } = await page();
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
        window.first = (await window.db.spaces.create()).id;
        const { answer } = await window.db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return String(answer);
      },
      { lock, url: relay.url, asked },
    );
    const first = await laptop.evaluate(() => window.first);
    await phone.evaluate(
      async ({ answer, first }) => {
        const { nc } = window;
        await window.db.account.completePairing(nc.pairingAnswer(answer));
        await window.until("the phone holds the laptop's first space", () =>
          window.db.spaces.get(first).catch(() => null),
        );
      },
      { answer: paired, first },
    );

    // The laptop creates a space after the pairing: the phone lists it,
    // first as joining with no role, then opened with its role.
    const later = await laptop.evaluate(async () => {
      const later = await window.db.spaces.create();
      return later.id;
    });
    const phoneSees = await phone.evaluate(async (later) => {
      const listed = await window.until(
        "the phone lists the later space, opened",
        async () =>
          (await window.db.spaces.list()).find(
            (space) => space.id === later && !space.joining,
          ),
      );
      return listed.role;
    }, later);
    assert.equal(phoneSees, "admin");

    // The phone creates one: the laptop lists it.
    const phones = await phone.evaluate(async () => {
      const space = await window.db.spaces.create();
      return space.id;
    });
    const laptopSees = await laptop.evaluate(async (phones) => {
      const listed = await window.until(
        "the laptop lists the phone's space, opened",
        async () =>
          (await window.db.spaces.list()).find(
            (space) => space.id === phones && !space.joining,
          ),
      );
      return listed.role;
    }, phones);
    assert.equal(laptopSees, "admin");
    assert.deepEqual(errors, []);
    assert.deepEqual(phoneErrors, []);
  } finally {
    relay.stop();
  }
});
