// Holds the rule for how a decided RFC changes (NOC-100, NOC-165):
// docs/rfc/README.md says that an RFC is published as a fresh text with each
// choice in its section and no list of decisions, that "Decisions" appears
// only with the first decision made after publication, that a later change
// is written into the RFC's text with the decision under "Decisions", that
// History is generated from the decision log (NOC-517): a pull request that
// changes an RFC adds a decision file with the RFC's topic, or says in its
// body why the change decides nothing, and that an RFC has no amendment
// sections. Its "What happens to
// your feedback" list and CONTRIBUTING.md say the same. The test
// checks that each rule is there and where it points; whether the wording is
// right is the review of the PR.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const readme = () => read("docs/rfc/README.md");

const HEADING = "How a decided RFC changes";
const ANCHOR = "#how-a-decided-rfc-changes";

/** The text under `## <heading>` in `markdown`, up to the next `## ` heading. */
const section = (markdown, heading) => {
  const [, rest] = markdown.split(`\n## ${heading}\n`);
  assert.ok(rest !== undefined, `no "## ${heading}" section`);
  return rest.split("\n## ")[0];
};

test(`the RFC README has a "${HEADING}" section with the rule`, () => {
  const rule = section(readme(), HEADING);
  assert.match(
    rule,
    /written into the (RFC's )?text/,
    "the change goes into the text",
  );
  assert.match(rule, /"History"/, "History records the change");
  assert.match(rule, /generated from the decision log/, "History is generated");
  assert.match(rule, /`rfc-NNNN`/, "the decision file names the RFC's topic");
  assert.match(
    rule,
    /`RFC-change: <reason>`/,
    "a change that decides nothing says why in the pull request's body",
  );
  assert.match(rule, /decides nothing/);
  assert.match(
    rule,
    /scripts\/check-rfc-history\.mjs/,
    "the rule names the check that holds it",
  );
  assert.match(rule, /"Decisions"/, "the decision goes under Decisions");
  assert.match(
    rule,
    /no amendment section/,
    "an RFC has no amendment sections",
  );
  assert.match(rule, /withdrawn/, "a withdrawn decision stays listed");
  assert.match(rule, /owner/, "a change to a decision waits for the owner");
});

test("the rule says a published RFC states its design directly, with no list of decisions", () => {
  const rule = section(readme(), HEADING);
  assert.match(rule, /states its design directly/);
  assert.match(rule, /section it belongs to/);
  assert.match(
    rule,
    /why not X\?/,
    "the options not taken where a reader asks",
  );
  assert.match(rule, /no list of decisions/);
  assert.match(rule, /"decision S13"/, "no references to a decision by its id");
});

test("the rule says Decisions appears only after publication, and the RFC's own History section holds only its pointer", () => {
  const rule = section(readme(), HEADING);
  assert.match(rule, /only once a decision is made after publication/);
  assert.match(rule, /new findings/);
  assert.match(rule, /holds only the line that points to it/);
  assert.match(rule, /never edit the same line/, "the reason: no conflicts");
  assert.match(rule, /git log/, "the drafts' history is in git");
});

test("the RFC README no longer says an RFC may have no discussion yet", () => {
  // NOC-165: every RFC has its own discussion now.
  assert.doesNotMatch(readme(), /no discussion yet/);
});

test("the RFC README speaks of amendments only to rule them out", () => {
  const rest = readme().replace(section(readme(), HEADING), "");
  assert.doesNotMatch(rest, /amendment/i);
});

test("the intro says each RFC is one complete text whose History is generated", () => {
  const intro = readme().split("\n| RFC |")[0];
  assert.match(intro, /complete text/);
  assert.match(intro, /"History"/);
  assert.match(intro, /`pnpm decisions --rfc NNNN`/);
});

test("the first end of a feedback point is a change to the RFC's text", () => {
  const ends = section(readme(), "What happens to your feedback");
  const first = ends.split("\n").find((line) => line.startsWith("1. "));
  assert.ok(first, "the list has no first item");
  assert.match(first, /change to the RFC's text/);
  assert.ok(first.includes(`(${ANCHOR})`), `the item does not link ${ANCHOR}`);
  assert.match(
    first,
    /pull request links back to the discussion/,
    "its pull request links the discussion",
  );
});

test("CONTRIBUTING.md names the same ends, without amendments", () => {
  const contributing = read("CONTRIBUTING.md")
    .split("\n")
    .find((line) => line.includes("What happens to your feedback"));
  assert.ok(
    contributing,
    'CONTRIBUTING.md does not link "What happens to your feedback"',
  );
  assert.doesNotMatch(contributing, /amendment/i);
  assert.match(
    contributing,
    /change to an RFC's text|change to the RFC's text/,
  );
});

test("every RFC is one complete text, so the README no longer says some are being rewritten", () => {
  const rfcs = readdirSync(join(root, "docs/rfc")).filter((f) =>
    /^\d{4}-.*\.md$/.test(f),
  );
  for (const file of rfcs) {
    // NOC-105: not even a link text or its History names an amendment.
    assert.doesNotMatch(
      read(`docs/rfc/${file}`),
      /Amendment/,
      `${file} still names an amendment`,
    );
  }
  assert.doesNotMatch(readme(), /being rewritten/);
});

test("a Decisions entry links its decision, which says who decided, why and what was not taken", () => {
  // NOC-362: pm, 2026-11-19, option (a). NOC-454: Carsten, 2026-11-23, B.
  const rule = section(readme(), HEADING);
  assert.match(
    rule,
    /when, what changed, and a link to its entry in the decision log/,
  );
  assert.doesNotMatch(rule, /who decided it and when/);
  assert.match(rule, /names nobody who decided/);
  assert.match(rule, /the decision log's entry says who decided/);
  assert.match(
    rule,
    /the decision log's entry says who decided, why, and which options were not taken/,
  );
});
