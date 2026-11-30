#!/usr/bin/env node
// The gate's lint and test of tauri-plugin-nocentraldb (NOC-674, Q2 B;
// Carsten, 2026-11-29). Tauri links GTK and WebKitGTK on Linux, so on a
// Linux machine without their headers (the package libwebkit2gtk-4.1-dev)
// the task skips and says why, and passes; with them, and always on macOS
// and Windows, it runs cargo on the plugin. The plugin's own CI job,
// .github/workflows/tauri.yml, runs it on Linux, macOS and Windows whatever
// the gate does. scripts/tauri-plugin-gate.test.mjs tests this.
//
//   node scripts/tauri-plugin-gate.mjs lint | test
//
// TAURI_PLUGIN_GATE_PLATFORM, TAURI_PLUGIN_GATE_PKG_CONFIG and
// TAURI_PLUGIN_GATE_CARGO stand in for the platform, pkg-config and cargo,
// for the tests.
import { spawnSync } from "node:child_process";

const CRATE = "tauri-plugin-nocentraldb";
const COMMANDS = {
  lint: [
    "clippy",
    "--locked",
    "-p",
    CRATE,
    "--all-targets",
    "--",
    "-D",
    "warnings",
  ],
  test: ["test", "--locked", "-p", CRATE],
};
/** The pkg-config names of what Tauri links on Linux. */
const LIBRARIES = ["webkit2gtk-4.1", "gtk+-3.0"];

const task = process.argv[2];
const args = COMMANDS[task];
if (args === undefined) {
  console.error("usage: tauri-plugin-gate.mjs lint | test");
  process.exit(2);
}
const platform = process.env.TAURI_PLUGIN_GATE_PLATFORM ?? process.platform;
if (platform === "linux") {
  const pkgConfig = process.env.TAURI_PLUGIN_GATE_PKG_CONFIG ?? "pkg-config";
  const found = spawnSync(pkgConfig, ["--exists", ...LIBRARIES], {
    stdio: "ignore",
  });
  if (found.status !== 0) {
    console.log(
      `${CRATE}:${task}: skipped: this Linux machine has no WebKitGTK 4.1 and GTK 3 headers (libwebkit2gtk-4.1-dev), which Tauri links. ` +
        "The tauri workflow (.github/workflows/tauri.yml) runs the plugin on Linux, macOS and Windows.",
    );
    process.exit(0);
  }
}
const cargo = process.env.TAURI_PLUGIN_GATE_CARGO ?? "cargo";
const result = spawnSync(cargo, args, { stdio: "inherit" });
process.exit(result.status ?? 1);
