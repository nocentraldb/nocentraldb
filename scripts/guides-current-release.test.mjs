// The getting-started guides and the npm package's README describe the
// current beta, 0.5 (NOC-917): their prose names no older release, and the
// browser guide's list of what the browser SDK does not do yet names nothing
// that 0.5 ships, such as `inMemory` (0.5.0's notes) or erasing a person
// (RFC 0009, "Erasing a person": `db.erasureRequest`, `db.erase`,
// `space.erasures.takeBack` in the TypeScript SDK, NOC-428).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const PAGES = [
  "docs/getting-started.md",
  "docs/getting-started-browser.md",
  "docs/getting-started-tauri.md",
  "packages/sdk/README.md",
];

/**
 * The prose of a Markdown text: without code blocks and code spans, and
 * without "from 0.X on", which dates when something shipped.
 */
const prose = (markdown) =>
  markdown
    .replace(/```[^\n]*\n[\s\S]*?```/g, "")
    .replace(/`[^`\n]+`/g, "")
    .replace(/\bfrom 0\.\d+ on\b/g, "");

/** The body of the level-2 section with this heading, or undefined. */
function section(markdown, heading) {
  const start = markdown.indexOf(`\n## ${heading}\n`);
  if (start < 0) return undefined;
  const body = markdown.slice(start + heading.length + 5);
  const end = body.search(/\n## /);
  return end < 0 ? body : body.slice(0, end);
}

for (const page of PAGES)
  test(`${page} names 0.5 and no older release`, () => {
    const text = prose(readFileSync(page, "utf8"));
    assert.match(text, /(?<![\d.])0\.5(?![\d])/, "names no 0.5");
    const old = text.match(/(?<![\d.])0\.[1-4](?:\.\d+)?(?![\d])/g) ?? [];
    assert.deepEqual(old, [], "names an older release");
  });

test("the Tauri guide takes the plugin and the SDK of 0.5 from the registries", () => {
  const guide = readFileSync("docs/getting-started-tauri.md", "utf8");
  assert.ok(
    guide.includes('tauri-plugin-nocentraldb = "=0.5.0-beta.2"'),
    "the plugin is not taken from crates.io at 0.5.0-beta.2",
  );
  assert.ok(
    guide.includes("npm install @nocentraldb/sdk@beta"),
    "the SDK is not installed from npm's beta",
  );
  assert.doesNotMatch(guide, /next beta|path dependency|Its alphas/);
});

test("the browser guide's list of what it does not do yet names nothing 0.5 ships", () => {
  const body = section(
    readFileSync("docs/getting-started-browser.md", "utf8"),
    "What the browser SDK does not do yet",
  );
  assert.ok(body, 'no section "What the browser SDK does not do yet"');
  assert.doesNotMatch(body, /inMemory/);
  assert.doesNotMatch(body, /erasure|Erasing/i);
});
