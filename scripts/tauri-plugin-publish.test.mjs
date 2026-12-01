// tauri-plugin-nocentraldb is published by publish-crates again (NOC-699,
// owner 2026-11-30): publishable.mjs lists it, so crates-publish packages it
// in the WebKitGTK image and publishes it, and semver-packages.mjs checks its
// public API for breaking changes. NOC-685 had kept it out with
// publish = false while CI could not build it.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

test("publishable.mjs lists tauri-plugin-nocentraldb as a publishable crate", () => {
  const r = spawnSync(
    process.execPath,
    ["scripts/release/publishable.mjs", "--json"],
    { cwd: root, encoding: "utf8" },
  );
  assert.equal(r.status, 0, r.stderr);
  const names = JSON.parse(r.stdout)
    .crates.filter((c) => c.publishable)
    .map((c) => c.name);
  assert.ok(names.includes("tauri-plugin-nocentraldb"), names.join(", "));
});
