#!/usr/bin/env node
// The test-change check (NOC-508): a pull request that removes a test, skips
// one, removes an assertion or changes an expected value in one is flagged.
//
// usage: check-test-changes [--base <rev>] [--head <rev>] [--pr-head <rev>]
//
// Without --base (the gate task repo:test-changes in `pnpm gates`) the base
// is origin/main; a checkout without it, such as CI's shallow gates job,
// compares nothing and says so, because the `changes` check
// (.github/workflows/changes.yml) runs this with the pull request's base and
// head on every pull request. A --base that does not exist is an error.
//
// The pull request's test files are compared as they stand at the merge base
// of base and head and at head (lib/test-changes/). A flagged pull request
// passes when one of its own commits (base..head, so never a commit of the
// base branch merged into it) carries a `Test-change: <reason>` trailer whose
// reason has at least two words; the check then prints the findings and the
// reasons, for pm's review and the daily note.
//
// In GitHub's merge queue (NOC-511) the `changes` check runs on the queue's
// commit, which squashes the pull request onto main: --base HEAD^1 --head
// HEAD, and --pr-head the pull request's head. The findings come from
// base..head as always, but the trailers from base..pr-head, the pull
// request's own commits, since the squash commit's message does not keep
// them as trailers.
//
// Without --pr-head, as in a release's verify on release/X.Y (NOC-1061),
// the range holds squash commits, whose message GitHub writes from the
// pull request's commits one after another: a `Test-change:` line sits in
// the middle of the body, where git reads no trailer. There, a
// `Test-change:` line anywhere in a commit's body counts. With --pr-head,
// in pull requests and the merge queue, only trailers count, as before.
//
// Exit 0 when nothing is flagged or a reason is given, 1 with one line per
// finding (a git error is a failure too, never a pass), 2 on a usage error.
import { realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { compare } from "./lib/test-changes/compare.mjs";
import { kindOf } from "./lib/test-changes/files.mjs";
import { scan } from "./lib/test-changes/scan.mjs";
import { changedPaths, fileAt, git, mergeBase } from "./release/lib/git.mjs";

const NAME = "check-test-changes";
const USAGE = `usage: ${NAME} [--base <rev>] [--head <rev>] [--pr-head <rev>]`;
const DEFAULT_BASE = "origin/main";

function parseArgs(argv) {
  const args = { head: "HEAD" };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    const name = { "--base": "base", "--head": "head", "--pr-head": "prHead" }[
      flag
    ];
    if (name) {
      if (!argv[i + 1]) return null;
      i += 1;
      args[name] = argv[i];
    } else {
      return null;
    }
  }
  return args;
}

/** The scans of `paths` as they stand at `ref`; a file absent there is left out. */
function scansAt(ref, paths) {
  const out = [];
  for (const path of paths) {
    const text = fileAt(ref, path);
    if (text !== null) out.push({ path, scan: scan(text, kindOf(path)) });
  }
  return out;
}

/**
 * A reason in words: at least two words of two letters or more, and not a
 * placeholder in angle brackets such as `<reason>`.
 */
export const isReason = (text) =>
  !/^<.*>$/.test(text) && (text.match(/\p{L}{2,}/gu) ?? []).length >= 2;

/**
 * The `Test-change:` reasons of the commits in base..head, each with its
 * commit: from the trailers of each message, or, with `anywhere`, from a
 * `Test-change:` line anywhere in its body (NOC-1061).
 */
function reasons(base, head, anywhere = false) {
  const format = anywhere
    ? "%h%x1f%B%x00"
    : "%h%x1f%(trailers:key=Test-change,valueonly,separator=%x1e)%x00";
  const log = git(["log", `--format=${format}`, `${base}..${head}`]);
  return log
    .split("\0")
    .filter((entry) => entry.trim())
    .flatMap((entry) => {
      const [commit, values = ""] = entry.trim().split("\x1f");
      return (anywhere ? lines(values) : values.split("\x1e"))
        .map((value) => value.trim())
        .filter(isReason)
        .map((reason) => ({ commit, reason }));
    });
}

/**
 * The values of the `Test-change:` lines of `body`, each with the lines
 * that continue it, indented, as a trailer's value continues.
 */
function lines(body) {
  const values = [];
  let open;
  for (const line of body.split("\n")) {
    const start = line.match(/^Test-change:\s*(.*)$/);
    if (start) {
      open = [start[1]];
      values.push(open);
    } else if (open && /^\s+\S/.test(line)) {
      open.push(line.trim());
    } else {
      open = undefined;
    }
  }
  return values.map((value) => value.join(" "));
}

const HOW = `The pull request removes, skips or loosens tests (above). If that is
intended, say why in words, in a trailer of one of its commits (the last
paragraph of the message):

    Test-change: <reason>

pm reads the reason in review, and the daily note lists the pull request
(factory/FACTORY.md, "Rules for every coding agent"). If it is not intended,
restore the tests.`;

const exists = (ref) => {
  try {
    git(["rev-parse", "--verify", "--quiet", `${ref}^{commit}`]);
    return true;
  } catch {
    return false;
  }
};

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
  const from = mergeBase(args.base, args.head);
  const paths = changedPaths(args.base, args.head).filter(kindOf);
  const findings = compare(scansAt(from, paths), scansAt(args.head, paths));
  if (findings.length === 0) return 0;
  const given =
    args.prHead === undefined
      ? reasons(args.base, args.head, true)
      : reasons(args.base, args.prHead);
  const print = given.length ? console.log : console.error;
  for (const f of findings) print(`${NAME}: ${f.path}: ${f.text}`);
  if (given.length === 0) {
    console.error(`\n${HOW}`);
    return 1;
  }
  for (const { commit, reason } of given) {
    print(`${NAME}: Test-change: ${reason} (${commit})`);
    if (process.env.GITHUB_ACTIONS === "true") {
      print(`::notice title=Test-change::${reason} (${commit})`);
    }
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
