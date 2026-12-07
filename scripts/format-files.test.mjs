// The list of format files in lib/format-files.mjs (NOC-835): it names
// files and directories that exist, each line rule names files that still
// hold such a line, the files the first design review of #686 named are on
// it, and every file of the core crates or the Rust SDK that carries a
// format marker is on it or in its commented list of exceptions.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  FORMAT_FILES,
  LINE_RULES,
  MARKER_EXCEPTIONS,
  matches,
} from "./lib/format-files.mjs";
import { git } from "./release/lib/git.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const SCHEMA = "crates/ncdb-relay/src/sqlite/schema.rs";

test("every entry on the list exists, and every file a line rule names holds such a line", () => {
  for (const path of FORMAT_FILES) {
    assert.ok(existsSync(join(root, path)), `${path} does not exist`);
  }
  for (const rule of LINE_RULES) {
    assert.ok(rule.paths.length > 0, rule.why);
    for (const path of rule.paths) {
      assert.ok(existsSync(join(root, path)), `${path} does not exist`);
      const text = readFileSync(join(root, path), "utf8");
      assert.ok(
        text.split("\n").some((line) => rule.line.test(line)),
        `${path} holds no ${rule.why}`,
      );
    }
  }
});

test("matches names the files on the list, and every file under a listed directory", () => {
  assert.ok(matches(SCHEMA));
  assert.ok(matches("infra/aws/src/relay.ts"));
  assert.ok(matches("crates/ncdb-core/src/model_lock/read.rs"));
  assert.ok(matches("docs/rfc/vectors/0003/invitation.cbor"));
  assert.ok(!matches("crates/ncdb-core/src/view/fold.rs"));
  assert.ok(!matches(`x/${SCHEMA}`));
  assert.ok(!matches("crates/ncdb-core/src/model_lock"));
});

test("the formats the design review of #686 named are on the list", () => {
  for (const path of [
    "crates/ncdb-core/src/envelope.rs",
    "crates/ncdb-core/src/seal.rs",
    "crates/ncdb-core/src/membership/person_key_wrap.rs",
    "crates/ncdb-core/src/personal.rs",
    "crates/ncdb-core/src/model_lock/mod.rs",
    "crates/ncdb-core/src/model_lock/write.rs",
    "crates/ncdb-core/src/model_lock/read.rs",
    "crates/ncdb-core/src/recovery.rs",
    "crates/nocentraldb/src/members/invitation.rs",
    "crates/ncdb-relay-server/src/invitation.rs",
    "crates/nocentraldb/src/erase.rs",
    "crates/nocentraldb/src/keys/file.rs",
    "crates/nocentraldb/src/keys/store.rs",
    "docs/rfc/vectors/0003/fields.txt",
    "crates/ncdb-core/src/rich_text/update.rs",
    "crates/ncdb-core/src/ids.rs",
    "crates/ncdb-relay-aws/src/item.rs",
    // Round 2 of the review.
    "crates/ncdb-core/src/recovery/bip39-english.txt",
    "crates/ncdb-core/src/fingerprint_words.rs",
    "crates/ncdb-core/src/fingerprint_words/pgp-word-list.txt",
    "crates/ncdb-relay-lambda/src/event.rs",
    "crates/ncdb-relay-lambda/src/s3.rs",
    "crates/ncdb-relay-server/src/http.rs",
  ]) {
    assert.ok(matches(path), `${path} is not on the list`);
  }
});

/** A format marker: a format's version, a versioned text prefix, or DDL. */
const MARKER =
  /\bconst\s+(FORMAT|VERSION)\b|"ncdb-[a-z-]+-\d+:|\bCREATE\s+(UNIQUE\s+)?(TABLE|INDEX)\b/;
/** The core crates and the Rust SDK, whose formats the list must cover. */
const SCANNED = [
  "crates/ncdb-core/src",
  "crates/ncdb-plugin/src",
  "crates/ncdb-relay/src",
  "crates/ncdb-relay-aws/src",
  "crates/ncdb-relay-lambda/src",
  "crates/nocentraldb/src",
];
const isTest = (path) => /(^|\/)tests?(\.rs|\/)|_tests?\.rs$/.test(path);

test("every file of the core crates or the Rust SDK with a format marker is on the list or an exception", () => {
  const files = git(["ls-files", "-z", "--", ...SCANNED], { cwd: root })
    .split("\0")
    .filter((path) => path.endsWith(".rs") && !isTest(path));
  const listed = new Set(LINE_RULES.flatMap((rule) => rule.paths));
  const missing = files.filter((path) => {
    if (matches(path) || listed.has(path) || path in MARKER_EXCEPTIONS) {
      return false;
    }
    return readFileSync(join(root, path), "utf8")
      .split("\n")
      .some((line) => MARKER.test(line));
  });
  assert.deepEqual(
    missing,
    [],
    "files with a format marker that are not listed",
  );
});

test("every exception names a file that exists and carries a marker, and says why", () => {
  for (const [path, why] of Object.entries(MARKER_EXCEPTIONS)) {
    assert.ok(existsSync(join(root, path)), `${path} does not exist`);
    assert.ok(why.split(/\s+/).length >= 5, `${path}: the reason is too short`);
    assert.ok(
      MARKER.test(readFileSync(join(root, path), "utf8")),
      `${path} carries no marker any more`,
    );
  }
});
