// The TypeScript SDK's package ships rich text (NOC-606; Carsten,
// 2026-11-28, NOC-603): its build compiles the core of
// crates/nocentraldb-wasm with the compiler cfg `ncdb_rich_text`, which
// holds the rich-text bridge; a core built with it exports a marker, the
// one packages/sdk/richText.mjs names; and the package's build refuses a
// module without it, so a package without rich text is never published by
// mistake. @nocentraldb/tiptap, the editor's package, is published with it
// (Carsten, 2026-11-28, NOC-609, A).
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import * as richText from "../packages/sdk/richText.mjs";

const { RICH_TEXT } = richText;
const requireRichText = (...args) => richText.requireRichText(...args);

const ROOT = join(import.meta.dirname, "..");
const read = (path) => readFileSync(join(ROOT, path), "utf8");

test("the package's build takes a module that holds the marker, and refuses one that does not", () => {
  const bytes = (text) => new TextEncoder().encode(text);
  assert.doesNotThrow(() =>
    requireRichText(bytes(`\0asm…${RICH_TEXT}…`), "core.wasm"),
  );
  assert.throws(
    () => requireRichText(bytes("\0asm…"), "core.wasm"),
    /core\.wasm holds no rich text/,
  );
});

test("the package's build compiles the core with the cfg and checks the module it ships", () => {
  const build = read("packages/sdk/build.mjs");
  assert.match(build, /--cfg ncdb_rich_text/);
  assert.match(build, /requireRichText\(\s*readFileSync\(MODULE\)/);
  assert.doesNotMatch(build, /refuseRichText/);
});

test("the core exports the marker richText.mjs names, and only with the cfg", () => {
  const core = read("crates/nocentraldb-wasm/src/lib.rs");
  const marker = /const RICH_TEXT: &str = "([^"]*)";/;
  assert.match(core, marker);
  assert.equal(core.match(marker)[1], RICH_TEXT);
  assert.match(core, /#\[cfg\(ncdb_rich_text\)\]\s*mod rich_text/);
});

test("@nocentraldb/tiptap is publishable, builds to dist/, and pins the SDK of its own version", () => {
  const tiptap = JSON.parse(read("packages/tiptap/package.json"));
  const sdk = JSON.parse(read("packages/sdk/package.json"));
  assert.equal(tiptap.private, undefined);
  assert.match(tiptap.scripts?.build ?? "", /tsc/);
  assert.equal(tiptap.peerDependencies["@nocentraldb/sdk"], sdk.version);
  assert.equal(tiptap.version, sdk.version);
  const listed = spawnSync(
    process.execPath,
    [join(ROOT, "scripts/release/publishable.mjs"), "--json"],
    { cwd: ROOT, encoding: "utf8" },
  );
  assert.equal(listed.status, 0, listed.stderr);
  const entry = JSON.parse(listed.stdout).npm.find(
    (p) => p.name === "@nocentraldb/tiptap",
  );
  assert.equal(entry?.publishable, true, JSON.stringify(entry));
});

// Yjs is the app's, shared with the editor's y-tiptap: two copies break
// Yjs's own checks, so the SDK takes it as an optional peer, pinned
// exactly, and needs it only for rich text (Carsten, 2026-11-27, NOC-564).
test("the SDK takes yjs as an optional, exactly pinned peer, never as its own dependency", () => {
  const pkg = JSON.parse(read("packages/sdk/package.json"));
  assert.equal(pkg.dependencies?.yjs, undefined);
  assert.match(pkg.peerDependencies?.yjs ?? "", /^\d+\.\d+\.\d+$/);
  assert.equal(pkg.peerDependenciesMeta?.yjs?.optional, true);
});

// Only an app that opens a rich-text binding needs Yjs: what the SDK's
// entry reaches through static imports imports no `yjs` at run time
// (`import type` is erased), so `nc.open` and everything else load without
// it, also unbundled; `space.richText` loads the binding with a dynamic
// import (Carsten, 2026-11-27, NOC-564).
test("nothing the SDK's entry imports statically imports yjs at run time", () => {
  const seen = new Set();
  const runtime = [];
  const visit = (path) => {
    if (seen.has(path)) return;
    seen.add(path);
    const source = read(path);
    for (const [, specifier] of source.matchAll(
      /^\s*(?:import|export)\s+(?!type\b)[^;]*?\bfrom\s+"([^"]+)";/gms,
    )) {
      if (specifier === "yjs") runtime.push(path);
      if (specifier.startsWith(".")) {
        visit(join(path, "..", specifier).replaceAll("\\", "/"));
      }
    }
  };
  visit("packages/sdk/src/index.ts");
  assert.deepEqual(runtime, []);
});
