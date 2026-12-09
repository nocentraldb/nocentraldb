// Builds the example for the browser, as an app crate on the Rust SDK
// builds itself, into target/tasks-rust-browser/ (OUT):
//
// 1. the crate tasks-rust-browser for wasm32-unknown-unknown, in release;
// 2. its JavaScript glue: wasm-bindgen with `--target web`, at the version
//    the root task `wasm-runner` installs into target/tools, into OUT/pkg/;
// 3. the page and its worker, copied from web/;
// 4. the relay the e2e test starts, ncdb-relay on SQLite, into OUT/.
//
// It writes the module's size, raw and gzipped, into OUT/size.json.
//
// Run as a script, it builds. The workflow browser-view.yml builds on the
// runner this way and runs the test in Playwright's image, which has no
// Rust (NOC-221); `prebuilt()` there uses what was built before.
//
//   node apps/tasks-rust-browser/build.mjs
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

export const APP = dirname(fileURLToPath(import.meta.url));
const ROOT = join(APP, "..", "..");
/** What the server serves: the page, its worker and the module. */
export const OUT = join(ROOT, "target", "tasks-rust-browser");
/** The local relay server the test starts. */
export const RELAY = join(OUT, "ncdb-relay");
const BINDGEN = join(ROOT, "target", "tools", "bin", "wasm-bindgen");
const MODULE = join(
  ROOT,
  "target",
  "wasm32-unknown-unknown",
  "release",
  "tasks_rust_browser.wasm",
);

const run = (command, args) => {
  const result = spawnSync(command, args, { cwd: ROOT, stdio: "inherit" });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed (${result.status})`);
  }
};

/** Builds the example and the relay into OUT. */
export const build = () => {
  if (!existsSync(BINDGEN)) {
    throw new Error(`${BINDGEN} is missing: run \`moon run repo:wasm-runner\``);
  }
  run("cargo", [
    "build",
    "--locked",
    "--release",
    "-p",
    "tasks-rust-browser",
    "--target",
    "wasm32-unknown-unknown",
  ]);
  rmSync(OUT, { recursive: true, force: true });
  mkdirSync(OUT, { recursive: true });
  run(BINDGEN, ["--target", "web", "--out-dir", join(OUT, "pkg"), MODULE]);
  for (const file of readdirSync(join(APP, "web"))) {
    copyFileSync(join(APP, "web", file), join(OUT, file));
  }
  run("cargo", [
    "build",
    "--locked",
    "-p",
    "ncdb-relay-server",
    "--bin",
    "ncdb-relay",
  ]);
  copyFileSync(join(ROOT, "target", "debug", "ncdb-relay"), RELAY);
  const wasm = readFileSync(join(OUT, "pkg", "tasks_rust_browser_bg.wasm"));
  const size = { bytes: wasm.length, gzipped: gzipSync(wasm).length };
  writeFileSync(join(OUT, "size.json"), `${JSON.stringify(size)}\n`);
  return size;
};

/** What was built before, with TASKS_RUST_BROWSER_PREBUILT=1; else null. */
export const prebuilt = () => {
  if (process.env.TASKS_RUST_BROWSER_PREBUILT !== "1") return null;
  for (const built of [join(OUT, "index.html"), RELAY]) {
    if (!existsSync(built)) {
      throw new Error(`${built} is missing: run build.mjs first`);
    }
  }
  return JSON.parse(readFileSync(join(OUT, "size.json"), "utf8"));
};

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  console.log(build());
}
