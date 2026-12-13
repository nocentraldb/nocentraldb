#!/usr/bin/env node
// The format check (NOC-835): a pull request that changes a storage or wire
// format carries the label `format`, so that the owner sees it among the
// pull requests he approves. The files that define a format, and the lines
// that count in files that hold more, are listed in lib/format-files.mjs:
// the list of the checkout that runs the check, together with each entry the
// diff adds to that list, so a pull request can add to the list it is
// checked against but not remove from it (NOC-959).
//
// usage: check-format-files [--base <rev>] [--head <rev>] [--diff-file <file>]
//                           [--labels <a,b,...>] [--needs-label]
//
// The diff is the pull request's: base..head from their merge base, or the
// unified diff in --diff-file (the workflow that sets the label reads it
// from the API, without checking out the pull request's code). Without
// --base and --diff-file (the gate task repo:format-files in `pnpm gates`)
// the base is origin/main; a checkout without it compares nothing and says
// so.
//
// --needs-label prints `true` or `false` and exits 0. --labels, the pull
// request's labels as CI reads them, fails a pull request with a format
// change and without the label `format`, and one with the label and no
// format change. Without either, the check lists the format changes and
// passes: locally there is no label to read.
//
// Exit 0 when it passes, 1 when the label and the changes disagree (a git
// error is a failure too, never a pass), 2 on a usage error.
import { readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { formatChanges } from "./lib/format-files.mjs";
import { git, mergeBase } from "./release/lib/git.mjs";

const NAME = "check-format-files";
const LABEL = "format";
const USAGE = `usage: ${NAME} [--base <rev>] [--head <rev>] [--diff-file <file>] [--labels <a,b,...>] [--needs-label]`;
const DEFAULT_BASE = "origin/main";

function parseArgs(argv) {
  const args = { head: "HEAD", needsLabel: false };
  const valued = {
    "--base": "base",
    "--head": "head",
    "--diff-file": "diffFile",
    "--labels": "labels",
  };
  for (let i = 0; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag === "--needs-label") {
      args.needsLabel = true;
    } else if (valued[flag]) {
      if (argv[i + 1] === undefined) return null;
      i += 1;
      args[valued[flag]] = argv[i];
    } else {
      return null;
    }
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

/** The pull request's diff from the merge base of base and head. */
const diffOf = (base, head) =>
  git([
    "diff",
    "--no-color",
    "--no-renames",
    "--no-ext-diff",
    "--unified=0",
    mergeBase(base, head),
    head,
  ]);

const HOW = `The pull request changes a storage or wire format (above), so it needs
the label \`${LABEL}\`. CI sets it (format-label.yml); if it has done so since
this check started, re-run the check. A pull request that holds the label
carries only the format change, its migration and its tests, opens its body
with the before/after box of the pull request template, and waits for the
owner (factory/CONFIG.md, "Merge rule").`;

export function main(argv) {
  const args = parseArgs(argv);
  if (!args) {
    console.error(USAGE);
    return 2;
  }
  let diff;
  if (args.diffFile !== undefined) {
    diff = readFileSync(args.diffFile, "utf8");
  } else {
    if (args.base === undefined) {
      if (!exists(DEFAULT_BASE)) {
        console.log(
          `${NAME}: no ${DEFAULT_BASE} in this checkout, so nothing is compared; the \`changes\` check compares every pull request with its base`,
        );
        return 0;
      }
      args.base = DEFAULT_BASE;
    }
    diff = diffOf(args.base, args.head);
  }
  const changes = formatChanges(diff);
  if (args.needsLabel) {
    console.log(changes.length > 0 ? "true" : "false");
    return 0;
  }
  const labelled = args.labels
    ?.split(",")
    .map((l) => l.trim())
    .includes(LABEL);
  if (changes.length === 0) {
    if (labelled) {
      console.error(
        `${NAME}: the pull request carries the label \`${LABEL}\` but changes no format; CI removes the label (format-label.yml), and a re-run of this check then passes`,
      );
      return 1;
    }
    console.log(`${NAME}: no format change`);
    return 0;
  }
  const fails = args.labels !== undefined && !labelled;
  const print = fails ? console.error : console.log;
  for (const { path, why } of changes) print(`${NAME}: ${path}: ${why}`);
  if (fails) {
    console.error(`\n${HOW}`);
    return 1;
  }
  print(
    labelled
      ? `${NAME}: the pull request carries the label \`${LABEL}\``
      : `${NAME}: its pull request needs the label \`${LABEL}\`, which CI sets`,
  );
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
