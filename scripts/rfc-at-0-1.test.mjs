// The RFCs say what release 0.1 builds, as the code holds it (NOC-362).
// These tests pin the facts that went stale after the RFCs were published:
// the AWS relay backend is built and deployed, the relay stores on SQLite
// locally or on DynamoDB with S3 at 0.1 (Postgres and adapters come later),
// the owning tab of a browser database is RFC 0006's design for 0.1,
// with its Safari limit, which RFC 0012 replaces later, and a browser database
// in memory for tests is built (NOC-919).
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { read, root, section } from "./lib/rfc-text.mjs";

const RELAY = "docs/rfc/0007-relay.md";
const VIEW = "docs/rfc/0006-local-view.md";
const DIAGRAM = "docs/rfc/0001-relay-in-the-middle.svg";

/** The visible labels of an SVG, one per <text> element. */
const labels = (svg) =>
  [...svg.matchAll(/<text[^>]*>([^<]*)<\/text>/g)].map((m) => m[1]);

test("RFC 0007 says the AWS backend is built and deployed", () => {
  const text = read(RELAY);
  assert.doesNotMatch(text, /AWS backend is not built/);
  assert.match(text, /AWS backend is built in `crates\/ncdb-relay-aws`/);
  assert.match(text, /\]\(\.\.\/relay-deploy\.md\)/);
  assert.match(text, /The Postgres backend is not built/);
});

test("RFC 0007 cites the decision file, not the retired DECISIONS.md", () => {
  assert.doesNotMatch(read(RELAY), /factory\/DECISIONS\.md/);
});

test("the relay diagram names only 0.1's storage as built", () => {
  const found = labels(read(DIAGRAM));
  assert.ok(found.includes("SQLite locally, or"), found.join(" | "));
  assert.ok(found.includes("DynamoDB with S3 on AWS"));
  const postgres = found.filter((l) => /Postgres/.test(l));
  assert.deepEqual(postgres, ["Postgres comes later"]);
  const adapter = found.filter((l) => /adapter/i.test(l));
  assert.deepEqual(adapter, ["An adapter, later"]);
});

test("RFC 0006's owning tab names Safari's limit and RFC 0012", () => {
  const browser = section(read(VIEW), "the-browser");
  assert.match(
    browser,
    /This is what the SDK does until the design of \[RFC 0012\]\(0012-multi-tab-browser-storage\.md\) is built and replaces it/,
  );
  assert.match(browser, /`nocentraldb\/<name>\/worker`/);
  assert.match(browser, /`waitingForTab` on `db\.durability`/);
  assert.match(browser, /NOC-352/);
  assert.match(browser, /NOC-355/);
});

// Each RFC says, right under its status, what release 0.1 builds of it: in
// one line that starts "**At 0.1.**" and then says "Built", "Partly built" or
// "Not built", naming what is not built. The status line itself stays as
// the owner's decision left it.
const rfcs = readdirSync(join(root, "docs/rfc"))
  .filter((file) => /^\d{4}-.*\.md$/.test(file))
  .map((file) => `docs/rfc/${file}`);

for (const path of rfcs) {
  test(`${path} says what 0.1 builds, under its status`, () => {
    const lines = read(path)
      .split("\n")
      .filter((l) => l.trim());
    const status = lines.findIndex((l) => l.startsWith("**Status.**"));
    assert.ok(status >= 0, "no status line");
    const next = lines[status + 1];
    assert.match(
      next,
      /^\*\*At 0\.1\.\*\* (Built|Partly built|Not built)\b/,
      `the line under the status is: ${next.slice(0, 80)}`,
    );
    if (!/^\*\*At 0\.1\.\*\* Built\.$/.test(next)) {
      assert.match(next, /[Nn]ot built/, "it names what is not built");
    }
  });
}

test("RFC 0009 says a browser database in memory is built (NOC-919)", () => {
  const line = read("docs/rfc/0009-sdk-api.md")
    .split("\n")
    .find((l) => l.startsWith("**At 0.1.**"));
  const [built, notBuilt] = line.split("Not built:");
  assert.match(
    built,
    /a throwaway database in memory for an app's tests, `nc\.open\(\{ inMemory: true \}\)`, which the TypeScript SDK takes in a browser/,
  );
  // The TypeScript SDK in Node.js, with its option inMemory there, is not built yet.
  assert.match(
    notBuilt,
    /the TypeScript SDK in Node\.js, with its options `path`, `keyFile`, `inMemory`, `agent` and `subAgent`/,
  );
});
