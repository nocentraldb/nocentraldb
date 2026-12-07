// The list of key and crypto files in lib/owner-reserved.mjs, which
// `.github/CODEOWNERS` keeps for the owner by AI_POLICY (NOC-403): its
// entries exist, the files the design review of #686 named are on it, and
// every file of the core crates or the Rust SDK that signs, verifies, seals,
// opens or draws a secret is on it or in its commented list of exceptions.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  CRYPTO_EXCEPTIONS,
  KEY_AND_CRYPTO,
  reserved,
} from "./lib/owner-reserved.mjs";
import { git } from "./release/lib/git.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");

/**
 * A call or use that handles keys or cryptography: a signature made or
 * checked, a seal made or opened, a key type, a cipher or KDF crate, or the
 * platform's secure generator. Comments are left out.
 */
const MARKER =
  /\b(getrandom|fill_bytes|getRandomValues|verify_strict|verify_record|sign_record|unwrap_person_key|seal_account_key\w*|open_account_key|open_answer|open_sealed|unseal|decrypt|encrypt|hpke|ed25519_dalek|x25519_dalek|aes_gcm|chacha20poly1305|hkdf|Hkdf|SigningKey|VerifyingKey)\b|\.verify\(|\bverify\(|\bseal::(seal|open)\b|\.sign\(|\bsign\(/;
const SCANNED = [
  "crates/ncdb-core/src",
  "crates/ncdb-plugin/src",
  "crates/ncdb-relay/src",
  "crates/ncdb-relay-aws/src",
  "crates/ncdb-relay-lambda/src",
  "crates/nocentraldb/src",
];
const isTest = (path) => /(^|\/)tests?(\.rs|\/)|_tests?\.rs$/.test(path);
const marked = (path) =>
  readFileSync(join(root, path), "utf8")
    .split("\n")
    .some((line) => !/^\s*\/\//.test(line) && MARKER.test(line));

test("every entry on the list exists", () => {
  for (const path of KEY_AND_CRYPTO) {
    assert.ok(existsSync(join(root, path)), `${path} does not exist`);
  }
});

test("the files the design review of #686 named are on the list", () => {
  for (const path of [
    "crates/ncdb-core/src/checks.rs",
    "crates/ncdb-core/src/receive.rs",
    "crates/ncdb-core/src/membership/input.rs",
    "crates/ncdb-core/src/membership/rights.rs",
    "crates/ncdb-core/src/membership/accounts.rs",
    "crates/ncdb-relay/src/relay.rs",
    "crates/ncdb-relay/src/admission.rs",
    "crates/ncdb-relay/src/pairing.rs",
    "crates/ncdb-relay/src/keys.rs",
    "crates/ncdb-relay/src/large.rs",
    "crates/nocentraldb/src/keys/store.rs",
  ]) {
    assert.ok(reserved(path), `${path} is not on the list`);
  }
});

test("every file of the core crates or the Rust SDK that handles keys or cryptography is on the list or an exception", () => {
  const files = git(["ls-files", "-z", "--", ...SCANNED], { cwd: root })
    .split("\0")
    .filter((path) => path.endsWith(".rs") && !isTest(path));
  const missing = files.filter(
    (path) => !reserved(path) && !(path in CRYPTO_EXCEPTIONS) && marked(path),
  );
  assert.deepEqual(
    missing,
    [],
    "files that handle keys or cryptography and are not listed",
  );
});

test("every exception names a file that exists and is marked, and says why", () => {
  for (const [path, why] of Object.entries(CRYPTO_EXCEPTIONS)) {
    assert.ok(existsSync(join(root, path)), `${path} does not exist`);
    assert.ok(!reserved(path), `${path} is listed and an exception`);
    assert.ok(why.split(/\s+/).length >= 5, `${path}: the reason is too short`);
    assert.ok(marked(path), `${path} is not marked any more`);
  }
});
