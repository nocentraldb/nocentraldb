// Runs check-nested-locks.mjs against throwaway git repositories that hold a
// root Cargo workspace and a separate workspace nested in it, with its own
// Cargo.lock, which names a root crate by path (as the Tauri test app and the
// first-sync benchmark do). A root change that the nested lock does not
// follow must fail the check before merge (NOC-677).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const here = dirname(fileURLToPath(import.meta.url));
const script = join(here, "check-nested-locks.mjs");
const toolchain = readFileSync(join(here, "..", "rust-toolchain.toml"), "utf8");

const sh = (cwd, cmd, args) => {
  const r = spawnSync(cmd, args, { cwd, encoding: "utf8" });
  assert.equal(r.status, 0, `${cmd} ${args.join(" ")}: ${r.stderr}`);
};
const write = (dir, file, text) => {
  mkdirSync(join(dir, dirname(file)), { recursive: true });
  writeFileSync(join(dir, file), text);
};
const crate = (name, deps = "") =>
  `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2024"\n\n[lib]\npath = "lib.rs"\n\n[dependencies]\n${deps}`;

/**
 * A git repository with the root workspace (crates a and b, a without
 * dependencies) and the nested workspace `nested/app`, whose package depends
 * on the root crate a by path. Both locks are written by cargo, offline (no
 * crate comes from a registry), and committed.
 */
const fixture = (t) => {
  const dir = mkdtempSync(join(tmpdir(), "check-nested-locks-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  write(dir, "rust-toolchain.toml", toolchain);
  write(
    dir,
    "Cargo.toml",
    '[workspace]\nmembers = ["crates/*"]\nresolver = "3"\n',
  );
  write(dir, "crates/a/Cargo.toml", crate("a"));
  write(dir, "crates/a/lib.rs", "");
  write(dir, "crates/b/Cargo.toml", crate("b"));
  write(dir, "crates/b/lib.rs", "");
  write(
    dir,
    "nested/app/Cargo.toml",
    `${crate("app", 'a = { path = "../../crates/a" }\n')}\n[workspace]\n`,
  );
  write(dir, "nested/app/lib.rs", "");
  write(dir, ".gitignore", "target/\n");
  sh(dir, "cargo", ["generate-lockfile", "--offline"]);
  sh(join(dir, "nested/app"), "cargo", ["generate-lockfile", "--offline"]);
  sh(dir, "git", ["init", "-q"]);
  sh(dir, "git", ["add", "."]);
  sh(dir, "git", [
    "-c",
    "user.name=t",
    "-c",
    "user.email=t@t",
    "commit",
    "-qm",
    "fixture",
  ]);
  return dir;
};
const run = (dir) =>
  spawnSync(process.execPath, [script], { cwd: dir, encoding: "utf8" });

test("passes when every nested Cargo.lock is current", (t) => {
  const dir = fixture(t);
  const r = run(dir);
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stdout, /nested\/app\/Cargo\.lock/);
});

test("fails and names the nested lock when a root dependency change leaves it stale", (t) => {
  const dir = fixture(t);
  // The root crate a gains a dependency, as when a root dependency is
  // updated; the root lock follows, the nested one does not.
  write(dir, "crates/a/Cargo.toml", crate("a", 'b = { path = "../b" }\n'));
  sh(dir, "cargo", ["generate-lockfile", "--offline"]);
  const r = run(dir);
  assert.equal(r.status, 1, r.stdout);
  assert.match(r.stderr, /nested\/app\/Cargo\.lock is not current/);
});

test("leaves the root Cargo.lock to the other gates", (t) => {
  const dir = fixture(t);
  // A stale root lock is cargo --locked's business in every Rust task.
  write(dir, "crates/b/Cargo.toml", crate("b", 'a = { path = "../a" }\n'));
  const r = run(dir);
  assert.equal(r.status, 0, r.stderr);
  assert.doesNotMatch(r.stdout, /^Cargo\.lock/m);
});

test("the gate runs the check, on the pinned toolchain, whenever a lock or manifest changes", () => {
  const { tasks } = parse(readFileSync(join(here, "..", "moon.yml"), "utf8"));
  const task = tasks["nested-locks"];
  assert.ok(task, "moon.yml has no task nested-locks");
  assert.equal(task.command, "node scripts/check-nested-locks.mjs");
  assert.ok(
    tasks.gates.deps.includes("~:nested-locks"),
    "gates does not run it",
  );
  assert.ok(
    task.deps.includes("~:rust-toolchain"),
    "it does not wait for the toolchain",
  );
  for (const input of [
    "/**/Cargo.toml",
    "/**/Cargo.lock",
    "/scripts/check-nested-locks.mjs",
  ]) {
    assert.ok(task.inputs.includes(input), `${input} is no input`);
  }
});
