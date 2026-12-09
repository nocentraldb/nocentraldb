// Runs session-start-deps.mjs in throwaway directories and checks the cargo
// build settings it gives a cloud session (NOC-838). A full `pnpm gates`
// filled a cloud session's disk allowance (about 70 GiB): its `target/` grew
// to 55.8 GiB with today's settings, and to 15.2 GiB without incremental
// compilation and debug info. The script writes those two settings into the
// user's cargo config, which lives only as long as the container, so local
// builds and CI keep the workspace's profile.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";

const script = join(
  dirname(fileURLToPath(import.meta.url)),
  "session-start-deps.mjs",
);
const fixtures = [];
after(() => {
  for (const dir of fixtures) rmSync(dir, { recursive: true, force: true });
});

/** A checkout whose node_modules is current, and an empty cargo home. */
function checkout() {
  const dir = mkdtempSync(join(tmpdir(), "session-start-cargo-"));
  fixtures.push(dir);
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "pnpm"), "#!/bin/sh\nexit 0\n");
  chmodSync(join(bin, "pnpm"), 0o755);
  writeFileSync(join(dir, "pnpm-lock.yaml"), "lockfileVersion: '9.0'\n");
  mkdirSync(join(dir, "node_modules"));
  const cargoHome = join(dir, "cargo-home");
  return { dir, bin, cargoHome, config: join(cargoHome, "config.toml") };
}

function run({ dir, bin, cargoHome }, remote = true) {
  const env = { PATH: `${bin}:${process.env.PATH}`, CARGO_HOME: cargoHome };
  if (remote) env.CLAUDE_CODE_REMOTE = "true";
  const result = spawnSync(process.execPath, [script], {
    cwd: dir,
    encoding: "utf8",
    env,
  });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout + result.stderr;
}

test("a cloud session builds without incremental compilation or debug info", () => {
  const fixture = checkout();
  run(fixture);
  const config = readFileSync(fixture.config, "utf8");
  assert.match(config, /^\[build\]\nincremental = false$/m);
  assert.match(config, /^\[profile\.dev\]\ndebug = 0$/m);
});

test("the settings are written even when node_modules is current", () => {
  const fixture = checkout();
  run(fixture);
  rmSync(fixture.config);
  run(fixture);
  assert.ok(existsSync(fixture.config));
});

test("settings already in place are left alone, silently", () => {
  const fixture = checkout();
  run(fixture);
  const before = readFileSync(fixture.config, "utf8");
  assert.equal(run(fixture), "");
  assert.equal(readFileSync(fixture.config, "utf8"), before);
});

test("a cargo config an earlier session start wrote is brought up to date", () => {
  const fixture = checkout();
  run(fixture);
  const current = readFileSync(fixture.config, "utf8");
  writeFileSync(fixture.config, `${current}[term]\nverbose = true\n`);
  run(fixture);
  assert.equal(readFileSync(fixture.config, "utf8"), current);
});

test("a cargo config the script did not write is kept, and the script says so", () => {
  const fixture = checkout();
  mkdirSync(fixture.cargoHome);
  writeFileSync(fixture.config, "[net]\nretry = 5\n");
  const out = run(fixture);
  assert.equal(readFileSync(fixture.config, "utf8"), "[net]\nretry = 5\n");
  assert.match(out, /kept/);
  assert.match(out, /CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0/);
});

test("outside a cloud session no cargo config is written", () => {
  const fixture = checkout();
  run(fixture, false);
  assert.equal(existsSync(fixture.config), false);
});
