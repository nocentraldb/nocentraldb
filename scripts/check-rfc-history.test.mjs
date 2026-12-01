// Runs check-rfc-history.mjs in throwaway git repositories (NOC-517). An
// RFC's History is generated from the decision log, so a pull request that
// changes an RFC adds a decision file whose topics name it (`rfc-NNNN`), or
// its body says why the change decides nothing, in a line
// `RFC-change: <reason>`. The passing cases come first; each mutant after
// them breaks one rule and must fail with its own message, so a rule that
// cannot fail is caught on every run.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const script = join(
  dirname(fileURLToPath(import.meta.url)),
  "check-rfc-history.mjs",
);
const fixtures = [];
after(() => {
  for (const dir of fixtures) rmSync(dir, { recursive: true, force: true });
});

const gitIn = (dir) => (args) => {
  const result = spawnSync("git", args, { cwd: dir, encoding: "utf8" });
  assert.equal(result.status, 0, `git ${args.join(" ")}: ${result.stderr}`);
  return result.stdout;
};

const write = (dir, files) => {
  for (const [file, content] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), content);
  }
};

const RFC9 = "docs/rfc/0009-sdk-api.md";
const RFC7 = "docs/rfc/0007-relay.md";
const OLD = "factory/decisions/2026-11-01-NOC-1-the-sdk-has-one-entry-point.md";
const NEW = "factory/decisions/2026-11-30-NOC-9-a-page-holds-1000-changes.md";

const decision = (topics, title = "A page holds 1,000 changes") =>
  [
    `# 2026-11-30 · NOC-9 · ${title}`,
    "",
    "- Decided by: pm",
    "- Why: one line",
    "- Instead of: another",
    `- Topics: ${topics}`,
    "",
  ].join("\n");

const BASE = {
  [RFC9]: "# RFC 0009\n\nA page holds 500 changes.\n",
  [RFC7]: "# RFC 0007\n\nThe relay keeps no keys.\n",
  "docs/rfc/0009.refs.md": "# References of RFC 0009\n",
  "docs/rfc/README.md": "# RFCs\n",
  [OLD]: decision("sdk, rfc-0009", "The SDK has one entry point"),
};

/**
 * A repository whose branch `main` holds BASE, and a branch `pr` checked out
 * on top of it with one commit holding `files`, its message `message`.
 */
function repo(files, message = "the pull request") {
  const dir = mkdtempSync(join(tmpdir(), "check-rfc-history-"));
  fixtures.push(dir);
  const git = gitIn(dir);
  git(["init", "--quiet", "--initial-branch=main"]);
  git(["config", "user.email", "test@example.com"]);
  git(["config", "user.name", "Test"]);
  git(["config", "commit.gpgsign", "false"]);
  write(dir, BASE);
  git(["add", "--all"]);
  git(["commit", "--quiet", "-m", "base"]);
  git(["checkout", "--quiet", "-b", "pr"]);
  write(dir, files);
  git(["add", "--all"]);
  git(["commit", "--quiet", "--allow-empty", "-m", message]);
  return dir;
}

/** Runs the check in `dir` against main, with `body` as the pull request's body when given. */
const check = (dir, body, args = ["--base", "main", "--head", "HEAD"]) => {
  const extra = [];
  if (body !== undefined) {
    const path = join(dir, ".git", "pr-body.md");
    writeFileSync(path, body);
    extra.push("--body-file", path);
  }
  const result = spawnSync(process.execPath, [script, ...args, ...extra], {
    cwd: dir,
    encoding: "utf8",
    env: { ...process.env, GITHUB_ACTIONS: "" },
  });
  return { status: result.status, out: result.stdout + result.stderr };
};

const CHANGED = { [RFC9]: "# RFC 0009\n\nA page holds 1,000 changes.\n" };
const REASON = "RFC-change: a typo fix, the sentence says what it said";

test("passes a pull request that changes no RFC", () => {
  const { status, out } = check(repo({ "src/a.rs": "fn a() {}\n" }), "");
  assert.equal(status, 0, out);
});

test("passes a change to an RFC's sidecar or the RFC index alone", () => {
  const dir = repo({
    "docs/rfc/0009.refs.md": "# References of RFC 0009\n\n## Pages\n",
    "docs/rfc/README.md": "# RFCs\n\nMore.\n",
  });
  const { status, out } = check(dir, "");
  assert.equal(status, 0, out);
});

test("passes an RFC change that adds a decision file with the RFC's topic", () => {
  const dir = repo({ ...CHANGED, [NEW]: decision("relay, rfc-0009") });
  const { status, out } = check(dir, "");
  assert.equal(status, 0, out);
});

test("passes an RFC change whose body says why it decides nothing, and prints the reason", () => {
  const { status, out } = check(
    repo(CHANGED),
    `## Summary\n\nA fix.\n\n${REASON}\n`,
  );
  assert.equal(status, 0, out);
  assert.match(out, /RFC 0009 changes with no decision file/);
  assert.match(out, /RFC-change: a typo fix, the sentence says what it said/);
});

test("passes a new RFC that comes with a decision file of its topic", () => {
  const dir = repo({
    "docs/rfc/0042-new.md": "# RFC 0042\n",
    [NEW]: decision("rfc-0042"),
  });
  const { status, out } = check(dir, "");
  assert.equal(status, 0, out);
});

test("does not count an RFC that main changed after the pull request forked", () => {
  const dir = repo({ "src/a.rs": "fn a() {}\n" });
  const git = gitIn(dir);
  git(["checkout", "--quiet", "main"]);
  write(dir, { [RFC7]: "# RFC 0007\n\nChanged on main.\n" });
  git(["commit", "--quiet", "--all", "-m", "main moves on"]);
  git(["checkout", "--quiet", "pr"]);
  const { status, out } = check(dir, "");
  assert.equal(status, 0, out);
});

test("without --base and with no origin/main it compares nothing and says so", () => {
  const { status, out } = check(repo(CHANGED), undefined, []);
  assert.equal(status, 0, out);
  assert.match(out, /no origin\/main in this checkout, so nothing is compared/);
});

test("an unknown option exits 2 with the usage", () => {
  const { status, out } = check(repo({}), undefined, ["--nope"]);
  assert.equal(status, 2);
  assert.match(out, /^usage: check-rfc-history/m);
});

/**
 * Each mutant breaks one rule; the check must fail with exit 1 and the
 * message given. [files, body, message]
 */
const mutants = {
  "an RFC change with no decision file and no reason": [
    CHANGED,
    "## Summary\n\nA change.\n",
    /RFC 0009 changes with no decision file of topic rfc-0009/,
  ],
  "an RFC change with no pull request body at all": [
    CHANGED,
    undefined,
    /RFC 0009 changes with no decision file of topic rfc-0009/,
  ],
  "a decision file of another RFC's topic": [
    { ...CHANGED, [NEW]: decision("relay, rfc-0007") },
    "",
    /RFC 0009 changes with no decision file of topic rfc-0009/,
  ],
  "a decision file whose topic only starts like the RFC's": [
    { ...CHANGED, [NEW]: decision("rfc-00090") },
    "",
    /RFC 0009 changes/,
  ],
  "a decision file that names the RFC only in its title": [
    { ...CHANGED, [NEW]: decision("relay", "rfc-0009 holds 1,000 changes") },
    "",
    /RFC 0009 changes/,
  ],
  "an existing decision file that gains the topic": [
    {
      ...CHANGED,
      [OLD]: decision("sdk, rfc-0009, pages", "The SDK has one entry point"),
    },
    "",
    /RFC 0009 changes/,
  ],
  "a decision file outside the decision log": [
    {
      ...CHANGED,
      "docs/decisions/2026-11-30-NOC-9-a-page-holds-1000-changes.md":
        decision("rfc-0009"),
    },
    "",
    /RFC 0009 changes/,
  ],
  "a second changed RFC that no decision names": [
    {
      ...CHANGED,
      [RFC7]: "# RFC 0007\n\nChanged.\n",
      [NEW]: decision("rfc-0009"),
    },
    "",
    /RFC 0007 changes with no decision file of topic rfc-0007/,
  ],
  "a reason that is the template's placeholder": [
    CHANGED,
    "RFC-change: <reason>\n",
    /RFC 0009 changes/,
  ],
  "a reason of one word": [CHANGED, "RFC-change: typo\n", /RFC 0009 changes/],
  "a reason that does not start its line": [
    CHANGED,
    "Write RFC-change: a typo fix, nothing decided\n",
    /RFC 0009 changes/,
  ],
};

for (const [name, [files, body, message]] of Object.entries(mutants)) {
  test(`fails ${name}`, () => {
    const { status, out } = check(repo(files), body);
    assert.equal(status, 1, out);
    assert.match(out, message);
    assert.match(out, /RFC-change: <reason>/, "the failure says how to pass");
  });
}

test("fails an RFC change whose reason stands only in a commit message", () => {
  const { status, out } = check(repo(CHANGED, `fix\n\n${REASON}`), "");
  assert.equal(status, 1, out);
  assert.match(out, /RFC 0009 changes/);
});

test("fails when git cannot compare, instead of passing", () => {
  const { status, out } = check(repo(CHANGED), REASON, [
    "--base",
    "no-such-branch",
    "--head",
    "HEAD",
  ]);
  assert.equal(status, 1, out);
  assert.match(out, /no-such-branch/);
});
