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
// NOC-1042: main's build also opens that data with an additive lock N+1,
// which adds an optional `note` to tasks. The laptop alone moves to it: it
// reads the old tasks with no note and writes one with a note, which syncs
// to the phone, still on 0.6.0-beta.4 with lock N; the phone reads the task
// and parks its note, with no new pairing. Once the phone moves to main
// with lock N+1 too, it reads the note it parked. The same runs with both
// devices on main's build, lock N to N+1.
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

/**
 * How long one test may take: a step that never ends fails the test, and
 * the job goes on, rather than waiting for its own limit (NOC-1056). A
 * test takes about 3 s.
 */
const TIMEOUT = 120_000;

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

/** Lock N+1: the lock one version on, with an optional text `note` on tasks, an additive successor. */
const lockNext = (() => {
  const next = structuredClone(lock);
  next.model.version += 1;
  next.collections.tasks.fields.note = {
    rule: 1,
    since: next.model.version,
    type: "ncdb/string",
  };
  return next;
})();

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

/** The model of lock N+1, as an app on it declares it. */
const MODEL_NEXT = MODEL.replace(
  'project: nc.link("projects"),',
  'project: nc.link("projects"),\n      note: nc.string(),',
);

/** The release of the package `page` loaded, as its build wrote it. */
const release = (page) =>
  page.evaluate(async () => (await import("/sdk/tauri/version.js")).VERSION);

/** A page of `context` at `url`, with the package loaded and helpers set. */
const page = async (context, url, errors) => {
  const opened = await context.newPage();
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate(
    ({ MODEL, MODEL_NEXT }) => {
      window.model = new Function("nc", `return ${MODEL}`)(window.nc);
      window.modelNext = new Function("nc", `return ${MODEL_NEXT}`)(window.nc);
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
      /** The title and status of the task `id` in `space` as `db` reads it with `model`, or null. */
      window.task = async (db, space, id, model = window.model) => {
        const held = await db.spaces.get(space).catch(() => null);
        const task = held && (await held.get(model.tasks, id));
        return task ? { title: task.title, status: task.status } : null;
      };
    },
    { MODEL, MODEL_NEXT },
  );
  return opened;
};

/** What 0.6.0-beta.4 writes, or main's build when `onMain`, each device in its context of `contexts` at its origin of `urls`; what the checks need. */
const writeOn06 = async (contexts, urls, errors, onMain = false) => {
  const laptop = await page(contexts.laptop, urls.laptop, errors);
  if (onMain) {
    assert.notEqual(await release(laptop), "0.6.0-beta.4", "main's build");
  } else {
    assert.equal(await release(laptop), "0.6.0-beta.4");
  }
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
  // A failure from here on stops the relay: the caller never gets it
  // (NOC-1056).
  try {
    const phone = await page(contexts.phone, urls.phone, errors);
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
        const project = (
          await space.create(model.projects, { name: "Upgrade" })
        ).ids[0];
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
        const before = db.sync.current().unconfirmed;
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
        return { id, unconfirmed, added: unconfirmed - before };
      },
      { lock, written },
    );
    assert.equal(
      pending.added,
      1,
      "the write waits on the phone as one change",
    );
    // NOC-1043, NOC-1056: the phone writes its own records into the account
    // space once that space reaches it, which can come after the app space's
    // task is readable and its changes confirmed (RFC 0010, "Which spaces a
    // new device joins"). Closed in that window, the phone keeps those
    // records unconfirmed beside its offline write. 0.6.0-beta.4 does too,
    // more rarely: about one run in 17 here, never alone in CI before.
    assert.ok(
      [1, 2].includes(pending.unconfirmed),
      `the offline write, and the account records if the close came first: ${pending.unconfirmed}`,
    );
    await laptop.close();
    await phone.close();
    return {
      relay,
      written: {
        ...written,
        phone: phoneMember,
        pending: pending.id,
        phoneUnconfirmed: pending.unconfirmed,
      },
    };
  } catch (error) {
    relay.stop();
    throw error;
  }
};

test("main's build opens what 0.6.0-beta.4 wrote in OPFS, keeps the pairing and syncs the pending change", {
  timeout: TIMEOUT,
}, async () => {
  const errors = [];
  // One context per device, as on two machines: each keeps its own OPFS.
  const contexts = {
    laptop: await browser.newContext(),
    phone: await browser.newContext(),
  };
  const server06 = await startServer({ port: 0, dist: old });
  const port = Number(new URL(server06.url).port);
  let relay;
  let closed06 = false;
  try {
    const wrote = await writeOn06(
      contexts,
      { laptop: server06.url, phone: server06.url },
      errors,
    );
    relay = wrote.relay;
    const { written } = wrote;
    await server06.close();
    closed06 = true;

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
              unconfirmed: onPhone ? written.phoneUnconfirmed : 0,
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
    if (!closed06) await server06.close();
    await contexts.laptop.close();
    await contexts.phone.close();
  }
  assert.deepEqual(errors, []);
});

/** The title and note of the task `id` in `space` as `db` reads it with `model`, and whether it shows `note` at all; null if not found. */
const noted = (page, model, written, id) =>
  page.evaluate(
    async ({ model, written, id }) => {
      const held = await window.db.spaces.get(written.space);
      const task = await held.get(window[model].tasks, id);
      return task
        ? { title: task.title, note: task.note ?? null, shown: "note" in task }
        : null;
    },
    { model, written, id },
  );

/**
 * NOC-1042: what `version` wrote, the laptop opens with main's build and the
 * additive lock N+1, while the phone stays on `version` and lock N; then the
 * phone moves to main's build and lock N+1 too. Each device has its own
 * origin, so one can move without the other. `version` null stands for
 * main's build.
 */
const additive = async (version) => {
  const errors = [];
  const contexts = {
    laptop: await browser.newContext(),
    phone: await browser.newContext(),
  };
  const dist = version ? old : undefined;
  const servers = {
    laptop: await startServer({ port: 0, dist }),
    phone: await startServer({ port: 0, dist }),
  };
  /** Serves main's build at the origin of `device` from now on. */
  const toMain = async (device) => {
    const port = Number(new URL(servers[device].url).port);
    await servers[device].close();
    servers[device] = await startServer({ port, dist: undefined });
  };
  let relay;
  try {
    const wrote = await writeOn06(
      contexts,
      { laptop: servers.laptop.url, phone: servers.phone.url },
      errors,
      version === null,
    );
    relay = wrote.relay;
    const { written } = wrote;

    // The laptop moves to main's build and lock N+1.
    await toMain("laptop");
    const laptop = await page(contexts.laptop, servers.laptop.url, errors);
    assert.notEqual(await release(laptop), "0.6.0-beta.4", "main's build");
    const onNext = await laptop.evaluate(
      async ({ lockNext, url }) => {
        const { nc, modelNext } = window;
        const db = await nc.open({
          model: modelNext,
          lock: lockNext,
          name: "laptop",
          relay: url,
        });
        window.db = db;
        return {
          identity: db.account.identity,
          member: db.member,
          code: await db.account.recoveryCode(),
        };
      },
      { lockNext, url: relay.url },
    );
    assert.deepEqual(
      onNext,
      { identity: written.identity, member: written.laptop, code: null },
      "the laptop keeps its account and member on lock N+1",
    );
    assert.deepEqual(
      await noted(laptop, "modelNext", written, written.task1),
      { title: "Write on 0.6", note: null, shown: true },
      "an old task reads with the note unset",
    );
    const id = await laptop.evaluate(async (written) => {
      const { db, modelNext } = window;
      const space = await db.spaces.get(written.space);
      const { ids } = await space.create(modelNext.tasks, {
        title: "Written on lock N+1",
        status: "open",
        priority: 4,
        note: "a field lock N does not know",
      });
      await window.until(
        "the relay confirmed the laptop's change",
        () => db.sync.current().unconfirmed === 0,
      );
      return ids[0];
    }, written);
    assert.deepEqual(
      await noted(laptop, "modelNext", written, id),
      {
        title: "Written on lock N+1",
        note: "a field lock N does not know",
        shown: true,
      },
      "a new write carries the note",
    );

    // The phone, still on lock N, syncs: it reads the task and parks the note.
    const phone = await page(contexts.phone, servers.phone.url, errors);
    if (version) assert.equal(await release(phone), version);
    const onN = await phone.evaluate(
      async ({ lock, url, written, id }) => {
        const { nc, model } = window;
        const db = await nc.open({
          model,
          lock,
          name: "phone",
          pairing: "request",
          relay: url,
        });
        window.db = db;
        await window.until("the relay confirmed the pending change", () => {
          const status = db.sync.current();
          if (status.refused !== 0 || status.error) {
            throw new Error(`sync: ${JSON.stringify(status)}`);
          }
          return status.unconfirmed === 0;
        });
        const task = await window.until(
          "the phone reads the laptop's task",
          () => window.task(db, written.space, id),
        );
        const space = await db.spaces.get(written.space);
        const status = await window.until("the phone parks the note", () => {
          const status = space.status.current();
          return Object.keys(status.parked).length > 0 && status;
        });
        return {
          identity: db.account.identity,
          member: db.member,
          task,
          parked: status.parked,
          newestModel: status.newestModel,
        };
      },
      { lock, url: relay.url, written, id },
    );
    assert.deepEqual(
      onN,
      {
        identity: written.identity,
        member: written.phone,
        task: { title: "Written on lock N+1", status: "open" },
        parked: { unknownField: 1 },
        newestModel: lockNext.model.version,
      },
      "the phone on lock N",
    );
    assert.deepEqual(
      await noted(phone, "model", written, id),
      { title: "Written on lock N+1", note: null, shown: false },
      "lock N reads no note",
    );
    await phone.evaluate(() => window.db.close());

    // The phone's change written offline reaches the laptop on lock N+1.
    const pending = await laptop.evaluate(async (written) => {
      const got = await window.until(
        "the laptop reads the pending change",
        () =>
          window.task(
            window.db,
            written.space,
            written.pending,
            window.modelNext,
          ),
      );
      await window.db.close();
      return got;
    }, written);
    assert.deepEqual(pending, {
      title: "Written offline on 0.6",
      status: "open",
    });

    // The phone moves to main's build and lock N+1: it reads the note it parked.
    await toMain("phone");
    const moved = await page(contexts.phone, servers.phone.url, errors);
    const after = await moved.evaluate(
      async ({ lockNext, written, id }) => {
        const { nc, modelNext } = window;
        const db = await nc.open({
          model: modelNext,
          lock: lockNext,
          name: "phone",
          pairing: "request",
        });
        window.db = db;
        const space = await db.spaces.get(written.space);
        const note = await window.until(
          "the phone folds the note",
          async () => {
            const task = await space.get(modelNext.tasks, id);
            return task?.note;
          },
        );
        return {
          member: db.member,
          note,
          parked: space.status.current().parked,
        };
      },
      { lockNext, written, id },
    );
    assert.deepEqual(after, {
      member: written.phone,
      note: "a field lock N does not know",
      parked: {},
    });
    await moved.evaluate(() => window.db.close());
  } finally {
    relay?.stop();
    await servers.laptop.close();
    await servers.phone.close();
    await contexts.laptop.close();
    await contexts.phone.close();
  }
  assert.deepEqual(errors, []);
};

test("main's build opens what 0.6.0-beta.4 wrote with an additive lock N+1, and the note syncs to a phone still on 0.6.0-beta.4 and lock N", {
  timeout: TIMEOUT,
}, async () => {
  await additive("0.6.0-beta.4");
});

test("main's build opens what it wrote with lock N with an additive lock N+1, and the note syncs to a phone still on lock N", {
  timeout: TIMEOUT,
}, async () => {
  await additive(null);
});
