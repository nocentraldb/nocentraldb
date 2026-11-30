// Builds @nocentraldb/sdk into dist/ (Carsten, 2026-11-12, NOC-274, point 3):
//
// 1. the core: the crate nocentraldb-wasm for wasm32, in release, with the
//    compiler cfg `ncdb_rich_text`, in the target directory the crates'
//    rich-text tasks use (NOC-606; Carsten, 2026-11-28, NOC-603);
// 2. its JavaScript glue: wasm-bindgen, at the version the root task
//    `wasm-runner` installs into target/tools, into dist/wasm/;
// 3. the TypeScript: tsc with tsconfig.build.json, into dist/;
// 4. the core of the `ncdb` bin (dist/ncdb.js): build-ncdb.mjs, into
//    dist/ncdb/, right after step 2 (NOC-415; Carsten, 2026-11-23,
//    NOC-443, A).
//
// After step 3, the build writes the package's version into
// dist/tauri/version.js, which the page's open sends the Tauri plugin: the
// plugin refuses a page of another release (RFC 0020, "The packages").
//
// The worker (dist/worker.js) finds dist/wasm/ with new URL(...,
// import.meta.url), so an app's bundler copies what dist/ holds.
//
// Steps 2 and 3 write into a directory of their own under target/, and the
// build then moves each file into dist/ with a rename, which replaces a file
// at once, and removes what it no longer builds. A page that loads dist/
// while another build runs, as the sdk-browser e2e files do in parallel,
// reads every file whole: emptying dist/ first left it without its module
// for as long as the build took (NOC-336).
//
//   node packages/sdk/build.mjs           the whole package
//   node packages/sdk/build.mjs --ts-only only step 3, for the schema
//                                          functions `ncdb model build` reads
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { requireRichText } from "./richText.mjs";
import { refuseTestTrap } from "./testTrap.mjs";

const PACKAGE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(PACKAGE, "..", "..");
const DIST = join(PACKAGE, "dist");
/** Where this build writes before it moves its files into DIST. */
const BUILD = join(ROOT, "target", "sdk-dist", `build-${process.pid}`);
const BINDGEN = join(ROOT, "target", "tools", "bin", "wasm-bindgen");
/** The target directory of the rich-text core, the crates' rich-text tasks' own. */
const TARGET = join(ROOT, "target", "rich-text");
const MODULE = join(
  TARGET,
  "wasm32-unknown-unknown",
  "release",
  "nocentraldb_wasm.wasm",
);

const run = (command, args, env = {}) => {
  const result = spawnSync(command, args, {
    cwd: ROOT,
    stdio: "inherit",
    env: { ...process.env, ...env },
  });
  if (result.status !== 0) {
    throw new Error(`${command} ${args.join(" ")} failed (${result.status})`);
  }
};

/** Every file under `dir`, as a path relative to it. */
const files = (dir) =>
  existsSync(dir)
    ? readdirSync(dir, { recursive: true, withFileTypes: true })
        .filter((entry) => entry.isFile())
        .map((entry) => relative(dir, join(entry.parentPath, entry.name)))
    : [];

/**
 * Moves every file of BUILD into DIST, each with a rename, and removes the
 * files of DIST that BUILD does not hold.
 */
const swap = () => {
  const built = new Set(files(BUILD));
  for (const file of built) {
    mkdirSync(dirname(join(DIST, file)), { recursive: true });
    renameSync(join(BUILD, file), join(DIST, file));
  }
  for (const file of files(DIST)) {
    if (!built.has(file)) rmSync(join(DIST, file));
  }
};

const tsOnly = process.argv.includes("--ts-only");

rmSync(BUILD, { recursive: true, force: true });
mkdirSync(BUILD, { recursive: true });
if (!tsOnly) {
  if (!existsSync(BINDGEN)) {
    throw new Error(`${BINDGEN} is missing: run \`moon run repo:wasm-runner\``);
  }
  const rustflags = [process.env.RUSTFLAGS, "--cfg ncdb_rich_text"]
    .filter(Boolean)
    .join(" ");
  run(
    "cargo",
    [
      "build",
      "--locked",
      "--release",
      "-p",
      "nocentraldb-wasm",
      "--target",
      "wasm32-unknown-unknown",
      "--target-dir",
      TARGET,
    ],
    { RUSTFLAGS: rustflags },
  );
  // A core that traps on a marker is for one browser test only (NOC-499).
  refuseTestTrap(readFileSync(MODULE), MODULE);
  // The package ships rich text, with the core's rule for authors of
  // another account (RFC 0013).
  requireRichText(readFileSync(MODULE), MODULE);
  run(BINDGEN, [
    "--target",
    "web",
    "--out-dir",
    join(BUILD, "wasm"),
    "--out-name",
    "nocentraldb_wasm",
    MODULE,
  ]);
  run("node", [join(PACKAGE, "build-ncdb.mjs"), join(BUILD, "ncdb")]);
}
// TypeScript's own entry, through Node: node_modules/.bin/tsc is a shell
// script, which Windows cannot spawn without a shell (the Tauri test app
// builds the SDK on every platform, NOC-672).
run(process.execPath, [
  join(ROOT, "node_modules", "typescript", "bin", "tsc"),
  "-p",
  join(PACKAGE, "tsconfig.build.json"),
  "--outDir",
  BUILD,
]);
// The sources hold a placeholder no release has (src/tauri/version.ts).
const VERSION_FILE = join(BUILD, "tauri", "version.js");
const { version } = JSON.parse(
  readFileSync(join(PACKAGE, "package.json"), "utf8"),
);
const source = readFileSync(VERSION_FILE, "utf8");
if (!source.includes('"0.0.0-source"')) {
  throw new Error(`${VERSION_FILE} holds no version placeholder`);
}
writeFileSync(
  VERSION_FILE,
  source.replace('"0.0.0-source"', JSON.stringify(version)),
);
swap();
rmSync(BUILD, { recursive: true, force: true });
