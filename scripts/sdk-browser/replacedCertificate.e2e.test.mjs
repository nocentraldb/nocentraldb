// `members.add` refuses an invitation whose certificate a newer account
// key statement replaced, when the adding database holds that statement
// only in another space (RFC 0010, "Losing a device"; NOC-977), whether
// the certificate carries a statement of its own or not (NOC-978). The
// refusal is `invalidCertificate` with the replaced-key text.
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

/** Opens `name` without a relay and gives its invitation's text and, if asked, its recovery code's words. */
const firstOpen = (at, name, words) =>
  at.evaluate(
    async ({ lock, name, words }) => {
      const { nc, model } = window;
      const db = await nc.open({ model, lock, name });
      const invitation = String(await db.invitation());
      const code = words
        ? [...(await db.account.recoveryCode()).words()].join(" ")
        : null;
      await db.close();
      return { invitation, words: code };
    },
    { lock, name, words },
  );

/**
 * The invitation `text` with its certificate's statement left out: the
 * layout without one, which ends in a zero byte (RFC 0003, "Invitation").
 * The certificate's signature does not cover the statement.
 */
const withoutStatement = (text) => {
  const prefix = "ncdb-invite-1:";
  const bytes = Buffer.from(text.slice(prefix.length), "base64url");
  assert.equal(bytes.length, 267);
  const plain = Buffer.concat([bytes.subarray(0, 162), Buffer.from([0])]);
  return prefix + plain.toString("base64url");
};

/**
 * Bob holds the newer statement only in the space he shares with Laila's
 * laptop, and adds the phone her laptop replaced to his own space, with
 * the phone's invitation passed through `offered`. Gives what the add
 * gave: "added", or the refusal's code and message.
 */
const addReplaced = async (offered) => {
  let added;
  const { page: laptop, errors } = await page();
  const { page: bob, errors: bobErrors } = await page();
  const { page: phone, errors: phoneErrors } = await page();
  const lailas = await firstOpen(laptop, "laptop", true);
  const bobs = await firstOpen(bob, "bob", false);
  const relay = await startRelay([
    "--allow-invitation",
    lailas.invitation,
    "--allow-invitation",
    bobs.invitation,
  ]);
  try {
    // Bob shares one space with the laptop and keeps one of his own.
    const { shared, own } = await bob.evaluate(
      async ({ lock, url, laptop }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "bob", relay: url });
        const shared = await window.db.spaces.create();
        const own = await window.db.spaces.create();
        const invitation = nc.invitation(laptop);
        const fingerprint = await shared.members
          .add(invitation, { role: "writer" })
          .catch((error) => error.fingerprint);
        await shared.members.add(invitation, { role: "writer", fingerprint });
        await window.until(
          "the relay confirmed Bob's changes",
          () => window.db.sync.current().unconfirmed === 0,
        );
        return { shared: shared.id, own: own.id };
      },
      { lock, url: relay.url, laptop: lailas.invitation },
    );

    // The laptop pairs the phone into Laila's account.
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
    const answer = await laptop.evaluate(
      async ({ lock, url, asked, shared }) => {
        const { nc, model } = window;
        window.db = await nc.open({ model, lock, name: "laptop", relay: url });
        await window.until("the laptop holds the shared space", () =>
          window.db.spaces.get(shared).catch(() => null),
        );
        const { answer } = await window.db.account.pair({
          kind: "device",
          invitation: nc.invitation(asked),
        });
        return String(answer);
      },
      { lock, url: relay.url, asked, shared },
    );
    // The phone's invitation once it is paired: certified under the
    // account key the laptop is about to replace.
    const stale = await phone.evaluate(async (answer) => {
      const { nc } = window;
      await window.db.account.completePairing(nc.pairingAnswer(answer));
      await window.until(
        "the relay confirmed the phone's records",
        () => window.db.sync.current().unconfirmed === 0,
      );
      const invitation = await window.db.invitation();
      return { text: String(invitation), member: invitation.member };
    }, answer);

    // The laptop removes the lost phone, which renews the account key and
    // carries the newer statement into the shared space, then writes a
    // task there after it. It tries again while it has not learnt the
    // phone's records yet, which writes nothing.
    const { notice, task } = await laptop.evaluate(
      async ({ words, shared, phone }) => {
        const { db, model } = window;
        const removed = await window.until("the laptop removes the phone", () =>
          db.account.removeMember(phone, { recover: words }).catch((error) => {
            if (error.code === "notFound") return null;
            throw error;
          }),
        );
        const space = await db.spaces.get(shared);
        const { ids } = await space.create(model.tasks, {
          title: "after the new key",
          status: "open",
          priority: 1,
        });
        await window.until(
          "the relay confirmed the laptop's changes",
          () => db.sync.current().unconfirmed === 0,
        );
        return { notice: removed.notice.code, task: ids[0] };
      },
      { words: lailas.words, shared, phone: stale.member },
    );
    assert.equal(notice, "accountKeyRenewed");

    // Bob reads the task, so he holds the statement written before it, in
    // the shared space only. He adds the phone to his own space, with the
    // fingerprint of the invitation he was given, so the account check
    // passes and only the replaced key can refuse the add.
    added = await bob.evaluate(
      async ({ shared, own, task, stale }) => {
        const { nc, db, model } = window;
        const space = await db.spaces.get(shared);
        await window.until("Bob reads the laptop's task", () =>
          space.get(model.tasks, task),
        );
        const mine = await db.spaces.get(own);
        const invitation = nc.invitation(stale);
        const fingerprint = await db.account.pairingFingerprint(invitation);
        return mine.members
          .add(invitation, { role: "writer", fingerprint })
          .then(
            () => "added",
            (error) => ({ code: error.code, message: error.message }),
          );
      },
      { shared, own, task, stale: offered(stale.text) },
    );
  } finally {
    relay.stop();
  }
  assert.deepEqual(errors, []);
  assert.deepEqual(bobErrors, []);
  assert.deepEqual(phoneErrors, []);
  return added;
};

const REPLACED =
  /the invitation's certificate is under an account key its account replaced/;

test("an add is refused when a newer statement replaced the certificate in another space only", async () => {
  const refused = await addReplaced((text) => text);
  assert.equal(refused.code, "invalidCertificate");
  assert.match(refused.message, REPLACED);
});

test("an add is refused when a held statement replaced the key of a certificate without a statement", async () => {
  const refused = await addReplaced(withoutStatement);
  assert.equal(refused.code, "invalidCertificate");
  assert.match(refused.message, REPLACED);
});
