// 0.7 opens what 0.6.0-beta.4 wrote in the browser (NOC-1040). The page
// first loads the package as npm published it at 0.6.0-beta.4
// (published.mjs): a laptop creates the account and a space with a project
// and tasks, a phone is paired into the account by text, both sync with
// the local relay, and then the phone writes a change offline. Then the
// same origin serves main's build instead, each device in the browser
// context it had, so main's build finds the same OPFS files and IndexedDB
// keys: each device
// keeps its account and member id and reads its space and objects, a
// second open finds the same and rebuilds nothing, the phone's pending
// change reaches the relay and the laptop, and what the laptop writes on
// 0.7 reaches the phone, with no new pairing. The relay is main's
// (build.mjs builds it) for both releases.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { build, prebuilt, ROOT } from "./build.mjs";
import { launch } from "./engine.mjs";
import { published } from "./published.mjs";
import { startRelay } from "./relay.mjs";
import { startServer } from "./server.mjs";

let browser;
let old;

before(async () => {
  if (process.env.SDK_BROWSER_PREBUILT === "1") prebuilt();
  else build();
  old = await published("0.6.0-beta.4");
  browser = await launch();
});

after(async () => {
  await browser?.close();
});

/** The lock the native fixture was written with, which both releases open. */
const lock = JSON.parse(
  readFileSync(
    join(
      ROOT,
      "crates/nocentraldb/tests/fixtures/0.6.0-beta.4/model.lock.json",
    ),
    "utf8",
  ),
);

const MODEL = `nc.model({
  tasks: nc.collection(
    {
      title: nc.string(),
      status: nc.oneOf(["open", "done"]),
      priority: nc.int(),
      project: nc.link("projects"),
    },
  ),
  projects: nc.collection({ name: nc.string() }),
})`;

/** The release of the package `page` loaded, as its build wrote it. */
const release = (page) =>
  page.evaluate(async () => (await import("/sdk/tauri/version.js")).VERSION);

/** A page of `context` at `url`, with the package loaded and helpers set. */
const page = async (context, url, errors) => {
  const opened = await context.newPage();
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate((MODEL) => {
    window.model = new Function("nc", `return ${MODEL}`)(window.nc);
    /** Polls `check` until it gives a value, for up to 30 seconds. */
    window.until = async (what, check) => {
      const start = Date.now();
      for (;;) {
        const got = await check();
        if (got) return got;
        if (Date.now() - start > 30000) throw new Error(`never: ${what}`);
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    };
    /** The title and status of the task `id` in `space`, or null. */
    window.task = async (db, space, id) => {
      const held = await db.spaces.get(space).catch(() => null);
      const task = held && (await held.get(window.model.tasks, id));
      return task ? { title: task.title, status: task.status } : null;
    };
  }, MODEL);
  return opened;
};

/** What 0.6.0-beta.4 writes at `url`, each device in its context of `contexts`; what the checks need. */
const writeOn06 = async (contexts, url, errors) => {
  const laptop = await page(contexts.laptop, url, errors);
  assert.equal(await release(laptop), "0.6.0-beta.4");
  const invitation = await laptop.evaluate(async (lock) => {
    const { nc, model } = window;
    const db = await nc.open({ model, lock, name: "laptop" });
    const code = await db.account.recoveryCode();
    const words = code.words();
    await code.confirm(code.challenge().map((at) => words[at - 1]));
    const invitation = String(await db.invitation());
    await db.close();
    return invitation;
  }, lock);
  const relay = await startRelay(["--allow-invitation", invitation]);
  const phone = await page(contexts.phone, url, errors);
  await phone.evaluate(
    async ({ lock, url }) => {
      const { nc, model } = window;
      window.db = await nc.open({
        model,
        lock,
        name: "phone",
        pairing: "request",
        relay: url,
      });
    },
    { lock, url: relay.url },
  );
  const asked = await phone.evaluate(async () =>
    String(await window.db.invitation()),
  );
  const written = await laptop.evaluate(
    async ({ lock, url, asked }) => {
      const { nc, model } = window;
      const db = await nc.open({ model, lock, name: "laptop", relay: url });
      window.db = db;
      const space = await db.spaces.create();
      const project = (await space.create(model.projects, { name: "Upgrade" }))
        .ids[0];
      const task1 = (
        await space.create(model.tasks, {
          title: "Write on 0.6",
          status: "open",
          priority: 1,
          project,
        })
      ).ids[0];
      const { answer } = await db.account.pair({
        kind: "device",
        invitation: nc.invitation(asked),
      });
      return {
        answer: String(answer),
        space: space.id,
        project,
        task1,
        identity: db.account.identity,
        laptop: db.member,
      };
    },
    { lock, url: relay.url, asked },
  );
  const phoneMember = await phone.evaluate(async (written) => {
    const { nc, db } = window;
    await db.account.completePairing(nc.pairingAnswer(written.answer));
    await window.until("the phone reads the task", () =>
      window.task(db, written.space, written.task1),
    );
    await window.until(
      "the relay confirmed the phone's changes",
      () => db.sync.current().unconfirmed === 0,
    );
    const member = db.member;
    await db.close();
    return member;
  }, written);
  await laptop.evaluate(async () => {
    const { db } = window;
    await window.until(
      "the relay confirmed the laptop's changes",
      () => db.sync.current().unconfirmed === 0,
    );
    await db.close();
  });
  // Offline, the phone marks the task done and adds one: the pending change.
  const pending = await phone.evaluate(
    async ({ lock, written }) => {
      const { nc, model } = window;
      const db = await nc.open({
        model,
        lock,
        name: "phone",
        pairing: "request",
      });
      const space = await db.spaces.get(written.space);
      let id;
      await space.write((tx) => {
        tx.update(model.tasks, written.task1, { status: "done" });
        id = tx.create(model.tasks, {
          title: "Written offline on 0.6",
          status: "open",
          priority: 2,
        });
      });
      const unconfirmed = db.sync.current().unconfirmed;
      await db.close();
      return { id, unconfirmed };
    },
    { lock, written },
  );
  assert.equal(pending.unconfirmed, 1, "one change waits on the phone");
  await laptop.close();
  await phone.close();
  return {
    relay,
    written: { ...written, phone: phoneMember, pending: pending.id },
  };
};

test("main's build opens what 0.6.0-beta.4 wrote in OPFS, keeps the pairing and syncs the pending change", async () => {
  const errors = [];
  // One context per device, as on two machines: each keeps its own OPFS.
  const contexts = {
    laptop: await browser.newContext(),
    phone: await browser.newContext(),
  };
  const server06 = await startServer({ port: 0, dist: old });
  const port = Number(new URL(server06.url).port);
  let relay;
  try {
    const wrote = await writeOn06(contexts, server06.url, errors);
    relay = wrote.relay;
    const { written } = wrote;
    await server06.close();

    // The same origin now serves main's build.
    const server = await startServer({ port, dist: undefined });
    try {
      const laptop = await page(contexts.laptop, server.url, errors);
      assert.notEqual(await release(laptop), "0.6.0-beta.4", "main's build");
      const phone = await page(contexts.phone, server.url, errors);
      const opened = { laptop, phone };
      for (const device of ["laptop", "phone"]) {
        for (const time of ["first", "second"]) {
          const seen = await opened[device].evaluate(
            async ({ lock, device, written }) => {
              const { nc, model } = window;
              const db = await nc.open({
                model,
                lock,
                name: device,
                ...(device === "phone" ? { pairing: "request" } : {}),
              });
              const space = await db.spaces.get(written.space);
              const project = await space.get(model.projects, written.project);
              const seen = {
                identity: db.account.identity,
                member: db.member,
                code: await db.account.recoveryCode(),
                project: project?.name,
                task1: await window.task(db, written.space, written.task1),
                pending: await window.task(db, written.space, written.pending),
                unconfirmed: db.sync.current().unconfirmed,
                rebuild: db.view.current().rebuild ?? null,
              };
              await db.close();
              return seen;
            },
            { lock, device, written },
          );
          const onPhone = device === "phone";
          assert.deepEqual(
            {
              ...seen,
              rebuild: time === "second" ? seen.rebuild : null,
            },
            {
              identity: written.identity,
              member: written[device],
              code: null,
              project: "Upgrade",
              task1: {
                title: "Write on 0.6",
                status: onPhone ? "done" : "open",
              },
              pending: onPhone
                ? { title: "Written offline on 0.6", status: "open" }
                : null,
              unconfirmed: onPhone ? 1 : 0,
              rebuild: null,
            },
            `${device}, ${time} open on main`,
          );
        }
      }

      // The pending change syncs, and the laptop reads it, with no pairing.
      await phone.evaluate(
        async ({ lock, url }) => {
          const { nc, model } = window;
          window.db = await nc.open({
            model,
            lock,
            name: "phone",
            pairing: "request",
            relay: url,
          });
          await window.until("the relay confirmed the pending change", () => {
            const status = window.db.sync.current();
            if (status.refused !== 0 || status.error) {
              throw new Error(`sync: ${JSON.stringify(status)}`);
            }
            return status.unconfirmed === 0;
          });
        },
        { lock, url: relay.url },
      );
      const back = await laptop.evaluate(
        async ({ lock, url, written }) => {
          const { nc, model } = window;
          const db = await nc.open({ model, lock, name: "laptop", relay: url });
          window.db = db;
          const pending = await window.until(
            "the laptop reads the pending change",
            () => window.task(db, written.space, written.pending),
          );
          const task1 = await window.task(db, written.space, written.task1);
          const space = await db.spaces.get(written.space);
          const { ids } = await space.create(model.tasks, {
            title: "Written on 0.7",
            status: "open",
            priority: 3,
          });
          return { pending, task1, id: ids[0] };
        },
        { lock, url: relay.url, written },
      );
      assert.deepEqual(back.pending, {
        title: "Written offline on 0.6",
        status: "open",
      });
      assert.deepEqual(back.task1, { title: "Write on 0.6", status: "done" });
      const onPhone = await phone.evaluate(
        async ({ written, id }) => {
          const got = await window.until(
            "the phone reads the laptop's change",
            () => window.task(window.db, written.space, id),
          );
          await window.db.close();
          return got;
        },
        { written, id: back.id },
      );
      assert.deepEqual(onPhone, { title: "Written on 0.7", status: "open" });
      await laptop.evaluate(() => window.db.close());
    } finally {
      await server.close();
    }
  } finally {
    relay?.stop();
    await contexts.laptop.close();
    await contexts.phone.close();
  }
  assert.deepEqual(errors, []);
});
