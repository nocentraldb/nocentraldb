// Tests scripts/release/cargo-in-image.sh, the cargo that publish-crates'
// verification runs as CRATES_PUBLISH_CARGO (NOC-699): it runs cargo in the
// image TAURI_BUILD_IMAGE names, with the arguments it was given, as the
// runner's user, on the checkout and the toolchain mounted read-only, with
// cargo's home and target directory inside the container, and hands the
// container no environment of the runner's, so no token reaches it. A fake
// `docker` and `rustup` on PATH record what the script asks of them.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  chmodSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const SCRIPT = join(
  dirname(fileURLToPath(import.meta.url)),
  "cargo-in-image.sh",
);
const IMAGE = `ghcr.io/nocentraldb/tauri-build@sha256:${"a".repeat(64)}`;

/** Runs the script in a fixture with fake docker and rustup; returns the docker argv. */
const run = (env = {}, args = ["package", "--locked", "-p", "x"]) => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "cargo-in-image-")));
  const bin = join(dir, "bin");
  const work = join(dir, "work");
  const rustupHome = join(dir, "rustup");
  const toolchain = join(rustupHome, "toolchains", "1.99.0-x86_64", "bin");
  mkdirSync(bin);
  mkdirSync(work);
  mkdirSync(toolchain, { recursive: true });
  const log = join(dir, "docker.args");
  writeFileSync(
    join(bin, "docker"),
    `#!/usr/bin/env bash\nprintf '%s\\n' "$@" > ${JSON.stringify(log)}\n`,
  );
  writeFileSync(
    join(bin, "rustup"),
    `#!/usr/bin/env bash\n[ "$1 $2" = "which cargo" ] && echo ${JSON.stringify(join(toolchain, "cargo"))}\n`,
  );
  chmodSync(join(bin, "docker"), 0o755);
  chmodSync(join(bin, "rustup"), 0o755);
  const r = spawnSync("bash", [SCRIPT, ...args], {
    cwd: work,
    encoding: "utf8",
    env: {
      PATH: `${bin}:/usr/bin:/bin`,
      HOME: dir,
      RUSTUP_HOME: rustupHome,
      ...env,
    },
  });
  let argv = null;
  try {
    argv = readFileSync(log, "utf8").trimEnd().split("\n");
  } catch {}
  return { ...r, argv, work, rustupHome, toolchain };
};

test("I1 without TAURI_BUILD_IMAGE it fails and runs nothing", () => {
  const r = run();
  assert.notEqual(r.status, 0);
  assert.match(r.stderr, /TAURI_BUILD_IMAGE/);
  assert.equal(r.argv, null);
});

test("I2 it runs cargo with its arguments in the image, removed afterwards", () => {
  const r = run({ TAURI_BUILD_IMAGE: IMAGE });
  assert.equal(r.status, 0, r.stderr);
  assert.equal(r.argv[0], "run");
  assert.ok(r.argv.includes("--rm"));
  const image = r.argv.indexOf(IMAGE);
  assert.ok(image > 0, "the image is not run");
  assert.deepEqual(r.argv.slice(image + 1), [
    "cargo",
    "package",
    "--locked",
    "-p",
    "x",
  ]);
});

test("I3 the checkout and the toolchain are mounted read-only, at their own paths", () => {
  const r = run({ TAURI_BUILD_IMAGE: IMAGE });
  const mounts = r.argv.filter((_, i) => r.argv[i - 1] === "--volume");
  assert.deepEqual(
    mounts.sort(),
    [`${r.rustupHome}:${r.rustupHome}:ro`, `${r.work}:${r.work}:ro`].sort(),
  );
  assert.equal(r.argv[r.argv.indexOf("--workdir") + 1], r.work);
});

test("I4 it runs as the runner's user, with cargo's home and target inside the container and the toolchain first on PATH", () => {
  const r = run({ TAURI_BUILD_IMAGE: IMAGE });
  const uid = spawnSync("id", ["-u"], { encoding: "utf8" }).stdout.trim();
  const gid = spawnSync("id", ["-g"], { encoding: "utf8" }).stdout.trim();
  assert.equal(r.argv[r.argv.indexOf("--user") + 1], `${uid}:${gid}`);
  const envs = r.argv.filter((_, i) => r.argv[i - 1] === "--env");
  assert.ok(envs.includes("CARGO_HOME=/tmp/cargo-home"), envs.join(" "));
  assert.ok(envs.includes("CARGO_TARGET_DIR=/tmp/target"), envs.join(" "));
  assert.ok(envs.includes("HOME=/tmp/home"), envs.join(" "));
  assert.ok(envs.includes(`RUSTUP_HOME=${r.rustupHome}`), envs.join(" "));
  const path = envs.find((e) => e.startsWith("PATH="));
  assert.ok(path?.startsWith(`PATH=${r.toolchain}:`), path);
});

test("I5 no variable of the runner reaches the container, a token included", () => {
  const r = run({
    TAURI_BUILD_IMAGE: IMAGE,
    CARGO_REGISTRY_TOKEN: "secret-token",
    ACTIONS_ID_TOKEN_REQUEST_TOKEN: "oidc",
    ACTIONS_ID_TOKEN_REQUEST_URL: "https://example.invalid",
    GITHUB_TOKEN: "gh",
  });
  assert.equal(r.status, 0, r.stderr);
  const text = r.argv.join("\n");
  assert.doesNotMatch(text, /secret-token|oidc|example\.invalid|\bgh\b/);
  const envs = r.argv.filter((_, i) => r.argv[i - 1] === "--env");
  for (const e of envs)
    assert.match(e, /=/, `--env ${e} passes the runner's value`);
  assert.ok(!r.argv.includes("--env-file"));
  assert.ok(!r.argv.some((a) => a.startsWith("--network=host")));
});
