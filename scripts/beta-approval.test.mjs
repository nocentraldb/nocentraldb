// Asserts the owner's decision on NOC-796 (carried out by NOC-799): a beta
// needs one approval from the owner, given in a needs-owner ticket that holds
// the approval package; after the owner's "Freigabe" pm merges the notes,
// cuts and pushes release/X.Y, pushes the beta tag and watches the run; the
// owner approves the staged npm packages; a stable release stays the owner's.
// It also asserts pm's allow rules of NOC-795 in .claude/settings.json, under
// "permissions", where Claude Code reads them.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");

/** The runbook section under `## heading`, up to the next level-2 heading. */
const section = (heading) => {
  const text = read("docs/release-management.md");
  const start = text.indexOf(`\n## ${heading}\n`);
  assert.ok(start >= 0, `docs/release-management.md has no "## ${heading}"`);
  const body = text.slice(start + heading.length + 5);
  const end = body.indexOf("\n## ");
  return end < 0 ? body : body.slice(0, end);
};

const PM_RULES = [
  "Bash(gh api -X PUT repos/nocentraldb/nocentraldb/pulls/*/merge *)",
  "Bash(gh api -X POST repos/nocentraldb/nocentraldb/pulls/*/ccr/ready_for_review)",
  "Bash(git push origin release/*)",
  "Bash(git push origin v*-beta.*)",
];

test("pm's allow rules sit under permissions.allow, where Claude Code reads them", () => {
  const settings = JSON.parse(read(".claude/settings.json"));
  assert.equal(settings.allow, undefined, "no top-level allow");
  for (const rule of PM_RULES) {
    assert.ok(
      settings.permissions.allow.includes(rule),
      `permissions.allow lacks ${rule}`,
    );
  }
});

test("no allow rule lets pm push a stable release's tag", () => {
  const { allow } = JSON.parse(read(".claude/settings.json")).permissions;
  for (const rule of allow) {
    assert.doesNotMatch(rule, /git push origin (v\*\)|refs\/tags\/\*|--tags)/);
  }
});

test("the beta's approval package is a needs-owner ticket that the coordinator's card links to", () => {
  const beta = section("Beta");
  assert.match(beta, /approval package/);
  assert.match(beta, /`needs-owner` ticket/);
  assert.match(beta, /card links to the ticket/);
  for (const part of [/scope/, /draft pull request/, /`texts\/`/, /dry run/]) {
    assert.match(beta, part);
  }
  assert.match(beta, /answers once/);
});

test("after the owner's Freigabe pm pushes the branch and the beta tag", () => {
  const beta = section("Beta");
  assert.match(beta, /"Freigabe"/);
  assert.match(beta, /\*\*Push the branch \(pm\)\.\*\*/);
  assert.match(beta, /\*\*Tag \(pm\)\.\*\*/);
  assert.doesNotMatch(beta, /\*\*Tag \(owner\)\.\*\*/);
  assert.doesNotMatch(beta, /\*\*Review the texts \(owner and PM\)\.\*\*/);
  assert.match(beta, /owner approves the staged npm packages/);
  assert.match(
    section("Branches"),
    /pm pushes it after the owner's "Freigabe"/,
  );
});

test("the PM's duties name the beta steps and keep a stable release with the owner", () => {
  const duties = section("The PM's duties");
  assert.match(duties, /approval package/);
  assert.match(duties, /pushes the beta tag/);
  assert.match(duties, /stable release.*owner/s);
  assert.doesNotMatch(duties, /The owner decides and pushes the tag\./);
});

test("a decision file records NOC-796 and narrows NOC-329's separate texts review", () => {
  const dir = join(root, "factory/decisions");
  const [file] = readdirSync(dir).filter((f) =>
    f.startsWith("2026-12-05-NOC-796-"),
  );
  assert.ok(
    file && existsSync(join(dir, file)),
    "no decision file for NOC-796",
  );
  const text = readFileSync(join(dir, file), "utf8");
  assert.match(text, /616702a4/);
  assert.match(text, /NOC-329/);
  assert.match(text, /Topics:.*release/);
});
