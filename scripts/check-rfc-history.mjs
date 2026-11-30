#!/usr/bin/env node
// The RFC History check (NOC-517). An RFC's History is generated from the
// decision log (`pnpm decisions --rfc NNNN`), one entry per decision whose
// topics name `rfc-NNNN`, so the RFC keeps no hand-written History and two
// pull requests that change one RFC never edit the same line. This check
// makes sure the History stays complete: a pull request that changes an RFC
// (docs/rfc/NNNN-<title>.md) adds a decision file to factory/decisions/
// whose topics name that RFC, or its body holds a line
//
//     RFC-change: <reason>
//
// that says, in words, why the change decides nothing (a typo, a wording
// that says the same, a link). A wording fix gets no History entry.
//
// usage: check-rfc-history [--base <rev>] [--head <rev>] [--body-file <path>]
//
// Without --base the base is origin/main; a checkout without it compares
// nothing and says so. The `changes` check (.github/workflows/changes.yml)
// runs it with the pull request's base, head and body. Only a decision file
// the pull request adds counts: one that gains a topic records nothing new.
// The reason is read from the body only, never from a commit message: the
// body is what pm and the owner read in review.
//
// Exit 0 when every changed RFC has its decision or a reason is given, 1
// with one line per RFC otherwise (a git error is a failure too, never a
// pass), 2 on a usage error.
import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { isReason } from "./check-test-changes.mjs";
import { parseDecision } from "./decisions.mjs";
import {
  addedPaths,
  changedPaths,
  fileAt,
  git,
  mergeBase,
} from "./release/lib/git.mjs";

const NAME = "check-rfc-history";
const USAGE = `usage: ${NAME} [--base <rev>] [--head <rev>] [--body-file <path>]`;
const DEFAULT_BASE = "origin/main";
const RFC = /^docs\/rfc\/(\d{4})-[^/]+\.md$/;
const DECISIONS = "factory/decisions";
const LINE = /^RFC-change:[ \t]*(.*)$/gm;

function parseArgs(argv) {
  const args = { head: "HEAD" };
  const names = { "--base": "base", "--head": "head", "--body-file": "body" };
  for (let i = 0; i < argv.length; i += 1) {
    const name = names[argv[i]];
    if (!name || !argv[i + 1]) return null;
    i += 1;
    args[name] = argv[i];
  }
  return args;
}

const exists = (ref) => {
  try {
    git(["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]);
    return true;
  } catch {
    return false;
  }
};

/** The four digits of each RFC the pull request adds or changes. */
const changedRfcs = (base, head) => [
  ...new Set(
    changedPaths(base, head, { filter: "ACMR" })
      .map((path) => RFC.exec(path)?.[1])
      .filter(Boolean),
  ),
];

/** The topics of every decision file the pull request adds. */
function addedTopics(base, head) {
  const from = mergeBase(base, head);
  const topics = new Set();
  for (const path of addedPaths(from, head, DECISIONS)) {
    const file = path.slice(DECISIONS.length + 1);
    if (file.includes("/") || !file.endsWith(".md")) continue;
    for (const topic of parseDecision(file, fileAt(head, path)).topics)
      topics.add(topic);
  }
  return topics;
}

/** The reasons in words of the body's `RFC-change:` lines. */
const reasons = (body) =>
  [...body.matchAll(LINE)].map((m) => m[1].trim()).filter(isReason);

const HOW = `An RFC's History is generated from the decision log (pnpm decisions --rfc NNNN),
so a pull request that changes an RFC adds a decision file to factory/decisions/
whose Topics name the RFC (rfc-NNNN). A change that decides nothing, such as a
typo or a wording that says the same, says why in a line of the pull request's
body instead:

    RFC-change: <reason>

(docs/rfc/README.md, "How a decided RFC changes").`;

export function main(argv) {
  const args = parseArgs(argv);
  if (!args) {
    console.error(USAGE);
    return 2;
  }
  if (args.base === undefined) {
    if (!exists(DEFAULT_BASE)) {
      console.log(
        `${NAME}: no ${DEFAULT_BASE} in this checkout, so nothing is compared; the \`changes\` check compares every pull request with its base`,
      );
      return 0;
    }
    args.base = DEFAULT_BASE;
  }
  const rfcs = changedRfcs(args.base, args.head);
  if (rfcs.length === 0) return 0;
  const topics = addedTopics(args.base, args.head);
  const missing = rfcs.filter((rfc) => !topics.has(`rfc-${rfc}`));
  if (missing.length === 0) return 0;
  const given = reasons(
    args.body === undefined ? "" : readFileSync(args.body, "utf8"),
  );
  const print = given.length ? console.log : console.error;
  for (const rfc of missing)
    print(
      `${NAME}: RFC ${rfc} changes with no decision file of topic rfc-${rfc}`,
    );
  if (given.length === 0) {
    console.error(`\n${HOW}`);
    return 1;
  }
  for (const reason of given) {
    print(`${NAME}: RFC-change: ${reason}`);
    if (process.env.GITHUB_ACTIONS === "true")
      print(`::notice title=RFC-change::${reason}`);
  }
  return 0;
}

const invoked = process.argv[1] && realpathSync(process.argv[1]);
if (invoked === realpathSync(fileURLToPath(import.meta.url))) {
  try {
    process.exitCode = main(process.argv.slice(2));
  } catch (error) {
    console.error(`${NAME}: ${error.message}`);
    process.exitCode = 1;
  }
}
