// Runs scripts/test-on-node-24.sh against a fake proto, node and cargo: it
// installs the pinned Node 24, runs the tests of the crate `ncdb` and of the
// SDK with it, and fails when another Node would run them (NOC-1092). The
// workflow step that calls it is held by scripts/ci-workflow.test.mjs.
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
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const SCRIPT = fileURLToPath(new URL("./test-on-node-24.sh", import.meta.url));
const PINNED = /^NODE_24="(24\.\d+\.\d+)"$/m;
const pinned = () => PINNED.exec(readFileSync(SCRIPT, "utf8"))?.[1];

/**
 * Runs the script. `installs` is the version the fake proto's Node reports,
 * null when proto installs none. `fails` names a command that fails. The
 * result's `log` holds each command that ran, after the Node it would use.
 */
const run = ({ installs = pinned(), fails = "" } = {}) => {
  const dir = mkdtempSync(join(tmpdir(), "node-24-"));
  try {
    const bin = join(dir, "bin");
    const proto = join(dir, "proto");
    const log = join(dir, "log");
    mkdirSync(bin);
    const exe = (path, body) => {
      writeFileSync(path, `#!/usr/bin/env bash\n${body}`);
      chmodSync(path, 0o755);
    };
    // A node that reports `version`, and logs any other call as itself.
    const node = (version) =>
      `if [ "$1" = --version ]; then echo "v${version}"; exit; fi
echo "v${version} node $*" >> "$FAKE_LOG"
case "node $*" in *"$FAKE_FAILS"*) [ -z "$FAKE_FAILS" ] || exit 1 ;; esac
`;
    exe(join(bin, "node"), node("26.0.0"));
    exe(join(dir, "node24"), node(installs));
    exe(
      join(bin, "proto"),
      `echo "proto $*" >> "$FAKE_LOG"
${
  installs === null
    ? ""
    : `mkdir -p "$PROTO_HOME/tools/node/$3/bin"
cp "${join(dir, "node24")}" "$PROTO_HOME/tools/node/$3/bin/node"`
}
`,
    );
    exe(
      join(bin, "cargo"),
      `echo "$(node --version) cargo $*" >> "$FAKE_LOG"
case "cargo $*" in *"$FAKE_FAILS"*) [ -z "$FAKE_FAILS" ] || exit 1 ;; esac
`,
    );
    const result = spawnSync("bash", [SCRIPT], {
      encoding: "utf8",
      env: {
        PATH: `${bin}:/usr/bin:/bin`,
        HOME: dir,
        PROTO_HOME: proto,
        FAKE_LOG: log,
        FAKE_FAILS: fails,
      },
    });
    return {
      status: result.status,
      output: result.stdout + result.stderr,
      log: existsSync(log)
        ? readFileSync(log, "utf8").trimEnd().split("\n")
        : [],
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
};

test("installs the pinned Node 24 and runs both suites with it", () => {
  const { status, output, log } = run();
  assert.equal(status, 0, output);
  const version = pinned();
  assert.equal(log[0], `proto install node ${version}`);
  assert.equal(log[1], `v${version} cargo test --locked -p ncdb`);
  assert.match(
    log[2],
    new RegExp(`^v${version} node \\S+/vitest/vitest\\.mjs run( |$)`),
  );
  assert.equal(log.length, 3);
});

test("fails before any test when another Node would run them", () => {
  for (const installs of ["26.15.1", "24.0.0", null]) {
    const { status, output, log } = run({ installs });
    assert.notEqual(status, 0, `Node ${installs} passed`);
    assert.match(output, /^::error title=[^:]+::.*not the pinned 24\./m);
    assert.equal(log.length, 1, log.join("\n"));
  }
});

test("fails when either suite fails", () => {
  for (const fails of ["cargo test", "vitest.mjs run"]) {
    assert.notEqual(run({ fails }).status, 0, `${fails} failed unnoticed`);
  }
});
