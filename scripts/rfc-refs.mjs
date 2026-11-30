#!/usr/bin/env node
// The check of the RFC sidecars (NOC-524). Each docs/rfc/NNNN.refs.md lists
// the statements of RFC NNNN that decide something, each under the RFC
// heading it stands in, as a short quote, and names what decided it: a file
// of the decision log, a ticket, a quote of factory/GENESIS.md or a quote of
// another RFC. docs/rfc/README.md, "The sidecar", gives the format. The check
// confirms that each section is a heading of the RFC, each quote still stands
// once in that section, each cited decision file exists and is current, each
// ticket id has the form factory/CONFIG.md gives, and each GENESIS or RFC
// quote still stands there. Whether a reference covers its statement is the
// design reviewer's question (factory/roles/design-reviewer.md), not this
// check's; whether a cited ticket exists in the tracker too, since the gate
// runs without the tracker. Node built-ins only.

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { readDecisions } from "./decisions.mjs";

const USAGE = `usage: node scripts/rfc-refs.mjs --check [--root <dir>]

Checks every RFC sidecar, docs/rfc/NNNN.refs.md, and prints each problem.
  --check        check the sidecars (the gate); prints nothing when they pass
  --root <dir>   the repository to check (for tests); by default this one`;

const RFC_DIR = "docs/rfc";
const DECISIONS = "factory/decisions";
const GENESIS = "factory/GENESIS.md";
const CONFIG = "factory/CONFIG.md";
const TICKET_ROW =
  /^\|\s*Ticket id in commits and PR titles\s*\|\s*`([A-Z][A-Z0-9]*)-<number>`/m;

const SIDECAR = /^(\d{4})\.refs\.md$/;
const LINE = /^- "(.+?)" → (.+)$/;
const KINDS =
  'use decision <file>, ticket <id>, GENESIS "<quote>" or RFC <NNNN> "<quote>"';
/** One reference at the start of the rest of a line; `; ` separates them. */
const REFERENCE = [
  [/^decision (\S+?)(?=; |$)/, "decision"],
  [/^ticket (\S+?)(?=; |$)/, "ticket"],
  [/^GENESIS "(.+?)"(?=; |$)/, "genesis"],
  [/^RFC (\d{4}) "(.+?)"(?=; |$)/, "rfc"],
];

/** Whitespace, line breaks included, counts as one space. */
const normal = (text) => text.replace(/\s+/g, " ").trim();
const count = (text, quote) => normal(text).split(normal(quote)).length - 1;

/** The RFC's sections: each heading's text, with the text up to the next heading. */
function sections(text) {
  const found = [];
  let fenced = false;
  let current = null;
  for (const line of text.split("\n")) {
    if (/^\s*```/.test(line)) fenced = !fenced;
    const heading = fenced ? null : /^#{1,6} (.+)$/.exec(line);
    if (heading) {
      current = { heading: heading[1].trim(), lines: [] };
      found.push(current);
    } else if (current) {
      current.lines.push(line);
    }
  }
  return found.map(({ heading, lines }) => ({
    heading,
    text: lines.join("\n"),
  }));
}

/** What every sidecar of one repository is checked against, read once. */
function context(root) {
  const rfcDir = join(root, RFC_DIR);
  const names = existsSync(rfcDir) ? readdirSync(rfcDir).sort() : [];
  const rfcs = new Map();
  for (const name of names) {
    const match = /^(\d{4})-.*\.md$/.exec(name);
    if (match) rfcs.set(match[1], `${RFC_DIR}/${name}`);
  }
  const decisionDir = join(root, DECISIONS);
  const decisions = new Map();
  if (existsSync(decisionDir)) {
    const { entries } = readDecisions(decisionDir);
    for (const { file } of entries) decisions.set(file, []);
    for (const { file, supersedes } of entries) {
      for (const old of supersedes) decisions.get(old)?.push(file);
    }
  }
  const read = (path) =>
    existsSync(join(root, path)) ? readFileSync(join(root, path), "utf8") : "";
  const prefix = TICKET_ROW.exec(read(CONFIG))?.[1];
  return { names, rfcs, decisions, read, prefix, genesis: read(GENESIS) };
}

/** The problems of one reference, given as the rest of a line after `→ `. */
function checkReferences(rest, number, ctx) {
  const problems = [];
  let left = rest;
  while (left !== "") {
    const hit = REFERENCE.map(([pattern, kind]) => [
      pattern.exec(left),
      kind,
    ]).find(([match]) => match);
    if (!hit) {
      problems.push(`unknown reference "${left.split("; ")[0]}"; ${KINDS}`);
      left = left.includes("; ") ? left.slice(left.indexOf("; ") + 2) : "";
      continue;
    }
    const [match, kind] = hit;
    left = left.slice(match[0].length).replace(/^; /, "");
    if (kind === "decision") {
      const by = ctx.decisions.get(match[1]);
      if (!by) {
        problems.push(`decision ${match[1]} is not in ${DECISIONS}/`);
      } else if (by.length > 0) {
        problems.push(
          `decision ${match[1]} is superseded by ${by.join(", ")}; cite the current decision`,
        );
      }
    } else if (kind === "ticket") {
      const form = ctx.prefix ? new RegExp(`^${ctx.prefix}-\\d+$`) : null;
      if (!form?.test(match[1])) {
        problems.push(
          `ticket ${match[1]} is not of the form ${ctx.prefix ?? "<prefix>"}-<number> (${CONFIG})`,
        );
      }
    } else if (kind === "genesis") {
      if (count(ctx.genesis, match[1]) === 0) {
        problems.push(`the quote is not in ${GENESIS}: "${match[1]}"`);
      }
    } else if (match[1] === number) {
      problems.push(
        `RFC ${number} cites itself; name what decided the statement`,
      );
    } else if (!ctx.rfcs.has(match[1])) {
      problems.push(`${RFC_DIR} has no RFC ${match[1]}`);
    } else if (count(ctx.read(ctx.rfcs.get(match[1])), match[2]) === 0) {
      problems.push(
        `the quote is not in ${ctx.rfcs.get(match[1])}: "${match[2]}"`,
      );
    }
  }
  return problems;
}

/**
 * The problems of one sidecar, each as `<line>: <problem>`, or as
 * ` <problem>` when it concerns the whole file.
 */
function checkSidecar(number, text, ctx) {
  const rfc = ctx.rfcs.get(number);
  if (!rfc) return [` ${RFC_DIR} has no RFC ${number}`];
  const problems = [];
  const lines = text.split("\n");
  const title = `# References of RFC ${number}`;
  if (lines[0] !== title) {
    problems.push(`1: the first line is not "${title}"`);
  }
  const rfcSections = sections(ctx.read(rfc));
  let section = null;
  lines.forEach((line, index) => {
    const at = `${index + 1}: `;
    if (index === 0 || line.trim() === "") return;
    const heading = /^## (.+)$/.exec(line);
    if (heading) {
      const name = heading[1].trim();
      const matching = rfcSections.filter((s) => s.heading === name);
      if (matching.length === 0) {
        problems.push(`${at}"## ${name}" is not a heading of ${rfc}`);
      }
      // Under a heading the RFC lacks, only the heading is reported.
      section = {
        name,
        text: matching.length ? matching.map((s) => s.text).join("\n") : null,
      };
      return;
    }
    if (!line.startsWith("- ")) {
      if (section) {
        problems.push(
          `${at}not a reference line; write - "<quote>" → <reference>; <reference>`,
        );
      }
      return;
    }
    if (!section) {
      problems.push(`${at}a reference line stands before any section heading`);
      return;
    }
    const match = LINE.exec(line);
    if (!match) {
      problems.push(
        `${at}not a reference line; write - "<quote>" → <reference>; <reference>`,
      );
      return;
    }
    const [, quote, rest] = match;
    const times = section.text === null ? 1 : count(section.text, quote);
    if (times === 0) {
      problems.push(
        `${at}the quote is not in section "${section.name}" of ${rfc}: "${quote}"`,
      );
    } else if (times > 1) {
      problems.push(
        `${at}the quote appears ${times} times in section "${section.name}"; quote enough to name one statement`,
      );
    }
    for (const problem of checkReferences(rest, number, ctx)) {
      problems.push(`${at}${problem}`);
    }
  });
  return problems;
}

/** The gate: every problem of every sidecar under `root`, empty when they pass. */
export function checkSidecars(root) {
  const ctx = context(root);
  const problems = [];
  for (const name of ctx.names.filter((n) => n.endsWith(".refs.md"))) {
    const path = `${RFC_DIR}/${name}`;
    const match = SIDECAR.exec(name);
    if (!match) {
      problems.push(`${path}: a sidecar is named NNNN.refs.md`);
      continue;
    }
    const own = checkSidecar(match[1], ctx.read(path), ctx);
    problems.push(...own.map((problem) => `${path}:${problem}`));
  }
  return problems;
}

function main(argv) {
  let values;
  try {
    ({ values } = parseArgs({
      args: argv,
      options: {
        check: { type: "boolean" },
        root: { type: "string" },
        help: { type: "boolean", short: "h" },
      },
    }));
  } catch (error) {
    process.stderr.write(`rfc-refs: ${error.message}\n${USAGE}\n`);
    return 2;
  }
  if (values.help) {
    process.stdout.write(`${USAGE}\n`);
    return 0;
  }
  if (!values.check) {
    process.stderr.write(`${USAGE}\n`);
    return 2;
  }
  const root =
    values.root ?? join(dirname(fileURLToPath(import.meta.url)), "..");
  const problems = checkSidecars(root);
  for (const problem of problems)
    process.stderr.write(`rfc-refs: ${problem}\n`);
  return problems.length > 0 ? 1 : 0;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
