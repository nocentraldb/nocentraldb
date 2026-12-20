// The Rust SDK in the browser, from an app's own crate (NOC-879): the
// example tasks-rust-browser, built for wasm32 with wasm-bindgen
// (build.mjs), runs the SDK in a dedicated worker. In one browser context
// it opens a database, writes tasks and reads them back through the
// declared index `byStatus`; it syncs with the local relay, ncdb-relay on
// SQLite, which this test starts; a second browser context pairs with the
// first through the relay's pairing mailbox (RFC 0019) and sees the first
// context's change.
//
// Each context's database lives on OPFS, opened with
// `OpenOptions::browser` (NOC-891); opfs.e2e.mjs tests what that keeps
// across a reload, and the one-tab limit.
//
// The relay lets the first context's account create spaces. That account is
// drawn when the context opens, so the test reads its invitation, then
// starts the relay with `--allow-invitation`; the SDK in a browser retries
// the relay at least every 5 s (NOC-757).
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `tasks-rust-browser:browser` and the workflow browser-view.yml run it,
// the workflow in Playwright's image on what was built before
// (TASKS_RUST_BROWSER_PREBUILT=1). SDK_BROWSER_ENGINE names the engine,
// Chromium when it names none (scripts/sdk-browser/engine.mjs).
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { engine, launch } from "../../../scripts/sdk-browser/engine.mjs";
import { build, prebuilt, RELAY } from "../build.mjs";
import { startServer } from "../server.mjs";

/** How long a step that waits for the relay may take. */
const WAIT = 30_000;

let server;
let browser;
let relay;
let relayDir;

/** A port no one listens on. */
const freePort = () =>
  new Promise((resolve, reject) => {
    const probe = createServer();
    probe.on("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });

/** Starts the relay at `port`, letting the account of `invitation` in. */
const startRelay = async (port, invitation) => {
  relayDir = mkdtempSync(join(tmpdir(), "tasks-rust-browser-relay-"));
  relay = spawn(
    RELAY,
    [
      "--database",
      join(relayDir, "relay.sqlite"),
      "--listen",
      `127.0.0.1:${port}`,
      "--allow-invitation",
      invitation,
    ],
    { stdio: ["ignore", "pipe", "inherit"] },
  );
  await new Promise((resolve, reject) => {
    let out = "";
    relay.stdout.on("data", (chunk) => {
      out += chunk;
      if (out.includes("\n")) resolve();
    });
    relay.on("exit", (code) =>
      reject(new Error(`ncdb-relay ended (${code}): ${out}`)),
    );
  });
};

before(async () => {
  const size = prebuilt() ?? build();
  console.log(
    `tasks-rust-browser: ${size.bytes} bytes of wasm, ${size.gzipped} gzipped`,
  );
  server = await startServer({ port: 0 });
  browser = await launch();
});

after(async () => {
  await browser?.close();
  await server?.close();
  relay?.kill();
  if (relayDir) rmSync(relayDir, { recursive: true, force: true });
});

/** The example in a fresh browser context; `call` runs a call in its worker. */
const device = async () => {
  const context = await browser.newContext();
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(server.url);
  await page.waitForSelector("body[data-ready='true']", { timeout: WAIT });
  const call = (method, ...args) =>
    page.evaluate(({ method, args }) => window.tasks(method, ...args), {
      method,
      args,
    });
  return { call, errors };
};

/** `promise`, or a failure naming `what` after `ms`. */
const within = (what, promise, ms = WAIT) =>
  Promise.race([
    promise,
    new Promise((_, reject) =>
      setTimeout(() => reject(new Error(`${what}: not in ${ms} ms`)), ms),
    ),
  ]);

/**
 * The pairing request `phone` posts to the account `identity`, once the
 * relay holds the account's mailbox: until a device of the account
 * follows it, the relay answers `unknown_mailbox`.
 */
const requestPairing = async (phone, identity) => {
  const start = Date.now();
  for (;;) {
    try {
      return await phone.call("requestPairing", identity);
    } catch (error) {
      if (!/UnknownMailbox/.test(error.message) || Date.now() - start > WAIT) {
        throw error;
      }
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
};

test(`an app's crate opens, writes, reads through an index, syncs and pairs in ${engine}`, async () => {
  const port = await freePort();
  const relayUrl = `ws://127.0.0.1:${port}`;

  // The first context opens its database, offline until the relay runs.
  const laptop = await device();
  await laptop.call("open", relayUrl, false);
  const invitation = await laptop.call("invitation");
  assert.match(invitation, /^ncdb-invite-1:/);
  const identity = await laptop.call("identity");
  assert.match(identity, /^[0-9a-f]{64}$/);

  // It writes tasks and reads them back through the declared index.
  const space = await laptop.call("createSpace");
  await laptop.call("addTask", space, "water the plants");
  await laptop.call("addTask", space, "buy bread");
  assert.deepEqual(await laptop.call("openTitles"), [
    "buy bread",
    "water the plants",
  ]);

  // It syncs with the local relay on SQLite.
  await startRelay(port, invitation);
  await within("the first context syncs", laptop.call("untilSynced"));

  // A second context pairs with the first through the relay's mailbox: the
  // first follows its account's pairing requests and challenges the second
  // context's request, the second shows the two words at the positions the
  // first drew, and the person types them into the first.
  await laptop.call("followPairing");
  const phone = await device();
  await phone.call("open", relayUrl, true);
  assert.equal(await phone.call("identity"), null);
  await within("the request", requestPairing(phone, identity));
  const positions = await within(
    "the first context challenges",
    laptop.call("challengePairing"),
  );
  assert.equal(positions.length, 2);
  const words = await within(
    "the second context shows two words",
    phone.call("pairingChallenged"),
  );
  assert.equal(words.length, 2);
  const added = await within(
    "the first context accepts",
    laptop.call("acceptPairing", words),
  );
  assert.equal(added, 1, "the first context adds the phone to its space");
  await within("the pairing completes", phone.call("pairingCompleted"));
  assert.equal(await phone.call("identity"), identity);

  // The second context sees what the first wrote, and its next change.
  await within(
    "the tasks arrive",
    phone.call("untilListed", "water the plants"),
  );
  await laptop.call("addTask", space, "call the plumber");
  await within(
    "the change arrives",
    phone.call("untilListed", "call the plumber"),
  );
  assert.deepEqual(await phone.call("openTitles"), [
    "buy bread",
    "call the plumber",
    "water the plants",
  ]);

  assert.deepEqual(laptop.errors, []);
  assert.deepEqual(phone.errors, []);
});
