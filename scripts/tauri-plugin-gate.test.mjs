// The gate's tasks of tauri-plugin-nocentraldb (NOC-674, Q2 B): on Linux
// they run only when the machine has the WebKitGTK 4.1 and GTK 3 headers
// that Tauri links, and otherwise skip and say why; on macOS and Windows
// they always run. The plugin's own CI job, .github/workflows/tauri.yml,
// runs it on all three platforms whatever the gate does. Against a fake
// pkg-config and a fake cargo.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const SCRIPT = join(root, "scripts", "tauri-plugin-gate.mjs");

/** A fake command at a path of its own: it logs its arguments and exits with `code`. */
const fake = (dir, name, code) => {
  const path = join(dir, name);
  writeFileSync(
    path,
    `#!/bin/sh\necho "${name} $*" >> "${join(dir, "log")}"\nexit ${code}\n`,
  );
  chmodSync(path, 0o755);
  return path;
};

const gate = (task, { headers, platform = "linux" }) => {
  const dir = mkdtempSync(join(tmpdir(), "tauri-plugin-gate-"));
  const result = spawnSync(process.execPath, [SCRIPT, task], {
    encoding: "utf8",
    env: {
      ...process.env,
      TAURI_PLUGIN_GATE_PLATFORM: platform,
      TAURI_PLUGIN_GATE_PKG_CONFIG: fake(dir, "pkg-config", headers ? 0 : 1),
      TAURI_PLUGIN_GATE_CARGO: fake(dir, "cargo", 0),
    },
  });
  let log = "";
  try {
    log = readFileSync(join(dir, "log"), "utf8");
  } catch {}
  return { ...result, log };
};

test("on Linux without the headers, lint and test skip, say why, and pass", () => {
  for (const task of ["lint", "test"]) {
    const run = gate(task, { headers: false });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.stdout, /skipped/);
    assert.match(run.stdout, /libwebkit2gtk-4\.1-dev/);
    assert.match(run.stdout, /tauri\.yml/);
    assert.doesNotMatch(run.log, /^cargo /m, "cargo ran without the headers");
  }
});

test("on Linux with the headers, lint and test run cargo on the plugin", () => {
  const lint = gate("lint", { headers: true });
  assert.equal(lint.status, 0, lint.stderr);
  assert.match(
    lint.log,
    /^cargo clippy --locked -p tauri-plugin-nocentraldb --all-targets -- -D warnings$/m,
  );
  const unit = gate("test", { headers: true });
  assert.match(unit.log, /^cargo test --locked -p tauri-plugin-nocentraldb$/m);
});

test("on macOS and Windows, lint and test always run, without asking pkg-config", () => {
  for (const platform of ["darwin", "win32"]) {
    const run = gate("test", { headers: false, platform });
    assert.equal(run.status, 0, run.stderr);
    assert.match(run.log, /^cargo test --locked -p tauri-plugin-nocentraldb$/m);
    assert.doesNotMatch(run.log, /^pkg-config /m);
  }
});

test("the plugin's moon tasks lint and test go through the script", () => {
  const tasks =
    parse(
      readFileSync(
        join(root, "crates/tauri-plugin-nocentraldb/moon.yml"),
        "utf8",
      ),
    ).tasks ?? {};
  for (const task of ["lint", "test"]) {
    assert.equal(
      tasks[task]?.command,
      `node $workspaceRoot/scripts/tauri-plugin-gate.mjs ${task}`,
    );
  }
});

test("an unknown task is a usage error", () => {
  const run = gate("build", { headers: true });
  assert.equal(run.status, 2);
});
