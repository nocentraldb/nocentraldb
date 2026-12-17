// `nc.verifyAccountSignature` answers RFC 0003's account-signature vectors
// in the browser as in Node and the Rust SDK (NOC-937; RFC 0003, "Account
// signature"; NOC-862). It verifies with the platform's Web Crypto, whose
// answer for a small-order key differs by platform, so every vector runs
// in the page, in each engine. Vitest runs the same vectors in Node
// (packages/sdk/test/accountSignature.test.ts).
//
// Not part of `pnpm gates`, which runs without browsers: the task
// `repo:sdk-browser` and the workflow browser-view.yml run it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { build, prebuilt, ROOT } from "./build.mjs";
import { launch } from "./engine.mjs";
import { startServer } from "./server.mjs";

const CASES = readFileSync(
  join(ROOT, "docs", "rfc", "vectors", "account-signature", "cases.txt"),
  "utf8",
);

/** A context as the file writes it: `<N x a>` is N letters a. */
const context = (text) => {
  const many = /^<(\d+) x a>$/.exec(text);
  return many ? "a".repeat(Number(many[1])) : text;
};

const cases = CASES.split("\n\n").map((block) => {
  const field = (name) => {
    const line = block.split("\n").find((l) => l.startsWith(`${name} `));
    if (line === undefined) throw new Error(`${name} in ${block}`);
    return line.slice(name.length + 1);
  };
  return {
    name: field("case"),
    identity: field("identity"),
    context: context(field("context")),
    bytes: field("bytes"),
    signature: field("signature"),
    number: field("number") === "none" ? null : Number(field("number")),
  };
});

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

test("every account-signature vector answers in the page the number the vectors say", async () => {
  assert.equal(cases.length, 20);
  assert.ok(cases.some((c) => c.name === "small-order-keys"));
  const page = await (await browser.newContext()).newPage();
  const errors = [];
  page.on("pageerror", (error) => errors.push(error));
  await page.goto(`${server.url}/`);
  await page.waitForFunction(() => window.ready === true);
  const answers = await page.evaluate(async (cases) => {
    const hex = (text) =>
      Uint8Array.from(text.match(/../g) ?? [], (pair) =>
        Number.parseInt(pair, 16),
      );
    const out = {};
    for (const c of cases) {
      out[c.name] = await window.nc.verifyAccountSignature(
        c.identity,
        c.context,
        hex(c.bytes),
        hex(c.signature),
      );
    }
    return out;
  }, cases);
  assert.deepEqual(
    answers,
    Object.fromEntries(cases.map((c) => [c.name, c.number])),
  );
  assert.deepEqual(errors, []);
});
