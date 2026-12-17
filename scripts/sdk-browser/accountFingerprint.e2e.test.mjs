// The fingerprint of this database's own account in the browser (NOC-994):
// a laptop pairs a phone directly, without a relay, and both give the
// same `db.account.fingerprint()` and `fingerprintWords()`, the `account`
// that `members.list()` gives for their own member; the phone has none
// before the pairing, and `fingerprintWordsMatch` checks chosen words.
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { randomInt } from "node:crypto";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { build, LOCK, prebuilt } from "./build.mjs";
import { launch } from "./engine.mjs";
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

/** A fresh page with the package loaded and `window.model` set; a fresh context, so a fresh OPFS. */
const page = async () => {
  const opened = await (await browser.newContext()).newPage();
  const errors = [];
  opened.on("pageerror", (error) => errors.push(error));
  await opened.goto(`${server.url}/`);
  await opened.waitForFunction(() => window.ready === true);
  await opened.evaluate(() => {
    window.model = window.nc.model({
      tasks: window.nc.collection({ title: window.nc.string() }),
    });
  });
  return { page: opened, errors };
};

/** The fingerprint `window.db` gives as digits and words, and the one its own member lists with in a space it creates. */
const read = () =>
  window.db.account.fingerprint().then(async (fingerprint) => {
    const words = await window.db.account.fingerprintWords();
    if (fingerprint === null) return { fingerprint, words, listed: null };
    const space = await window.db.spaces.create();
    const me = (await space.members.list()).find((member) => member.self);
    return { fingerprint, words: [...words], listed: me.account };
  });

test("every device of the account gives the same fingerprint, and the check matches its words", async () => {
  const { page: laptop, errors } = await page();
  const { page: phone, errors: phoneErrors } = await page();
  const asked = await phone.evaluate(async (lock) => {
    const { nc, model } = window;
    window.db = await nc.open({
      model,
      lock,
      name: "phone",
      pairing: "request",
    });
    return {
      invitation: String(await window.db.invitation()),
      before: await window.db.account.fingerprint(),
      beforeWords: await window.db.account.fingerprintWords(),
    };
  }, lock);
  assert.equal(asked.before, null, "no fingerprint while waiting");
  assert.equal(asked.beforeWords, null);

  const answer = await laptop.evaluate(
    async ({ lock, invitation }) => {
      const { nc, model } = window;
      window.db = await nc.open({ model, lock, name: "laptop" });
      const { answer } = await window.db.account.pair({
        kind: "device",
        invitation: nc.invitation(invitation),
      });
      return String(answer);
    },
    { lock, invitation: asked.invitation },
  );
  await phone.evaluate(async (answer) => {
    await window.db.account.completePairing(window.nc.pairingAnswer(answer));
  }, answer);

  const onLaptop = await laptop.evaluate(read);
  const onPhone = await phone.evaluate(read);
  assert.match(onLaptop.fingerprint, /^\d{5}( \d{5}){11}$/);
  assert.equal(onLaptop.words.length, 32);
  assert.equal(onLaptop.listed, onLaptop.fingerprint, "the members list's own");
  assert.deepEqual(onPhone, onLaptop, "the same on both devices");

  // Three positions picked at random now, as an app picks them when it
  // checks; the person types the words, here in other letter cases.
  const words = onLaptop.words;
  const positions = new Set();
  while (positions.size < 3) positions.add(1 + randomInt(32));
  const [a, b, c] = [...positions];
  const word = (position) => words[position - 1];
  const checks = await laptop.evaluate(
    async (chosen) => {
      const check = (words) =>
        window.db.account
          .fingerprintWordsMatch(words)
          .catch((error) => error.code);
      return {
        match: await check(chosen.match),
        other: await check(chosen.other),
        none: await check([]),
        two: await check(chosen.match.slice(0, 2)),
        twice: await check([...chosen.match.slice(0, 2), chosen.match[0]]),
      };
    },
    {
      match: [
        { position: a, word: word(a).toUpperCase() },
        { position: b, word: ` ${word(b)} ` },
        { position: c, word: word(c).toLowerCase() },
      ],
      other: [
        { position: a, word: word(a) },
        { position: b, word: word(b) },
        { position: c, word: word(c === 1 ? 2 : c - 1) },
      ],
    },
  );
  assert.deepEqual(checks, {
    match: true,
    other: false,
    none: "invalidValue",
    two: "invalidValue",
    twice: "invalidValue",
  });
  assert.deepEqual(errors, []);
  assert.deepEqual(phoneErrors, []);
});
