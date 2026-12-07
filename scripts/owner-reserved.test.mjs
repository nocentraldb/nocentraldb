// The list of key and crypto files in lib/owner-reserved.mjs, which
// `.github/CODEOWNERS` keeps for the owner by AI_POLICY (NOC-403): its
// entries exist, the files the design review of #686 named are on it, and
// every file of the core crates or the Rust SDK that signs, verifies, seals,
// opens or draws a secret, or holds, makes, derives, stores or deletes a
// key, is on it or in its commented list of exceptions, which holds only
// files that draw public ids, nonces or jitter, or re-export.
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
 * checked, a seal made or opened, a key type or a secret held in memory, a
 * cipher or KDF crate, a key derived or generated, or the platform's secure
 * generator. Comments are left out.
 */
const MARKER = new RegExp(
  [
    // Signatures, seals and their checks.
    String.raw`\b(verify_strict|verify_record|sign_record|unwrap_person_key|wrap_person_key|seal_account_key\w*|open_account_key|open_answer|open_sealed|unseal|decrypt|encrypt)\b`,
    String.raw`\.verify\(|\bverify\(|\bseal::(seal|open)\b|\.sign\(|\bsign\(`,
    // Key types and the crates that make, derive or hold keys.
    String.raw`\b(hpke|ed25519_dalek|x25519_dalek|aes_gcm|chacha20poly1305|hkdf|Hkdf|argon2|Argon2|pbkdf2|SigningKey|VerifyingKey|StaticSecret|SecretKey|PersonKey|SecretStore|Zeroizing|zeroize)\b`,
    // Where keys are kept, made and deleted.
    String.raw`\bkeys::(browser|store)\b|\b(load_or_create|secure_delete|key_file)\b`,
    // Recovery and admission.
    String.raw`\b(recovery_code|admission_keys)\b|\brecover\(`,
    // Person keys, personal values, answers, admissions and shreds.
    String.raw`\bpersonal::(open|seal)\b|\b(seal_answer|open_personal|admits|delete_person_keys|put_person_keys|shred)\b`,
    // Key derivation and generation.
    String.raw`\b(derive_key|derive_\w*key\w*|recovery_key|RecoveryKey|RecoveryCode|MemberKey|AccountKey|SpaceKey)\b`,
    String.raw`\bKeys::(generate|recovered|pairing)\b|\b\w*(Key|Secret)::(from_bytes|from_seed|generate)\b`,
    // The platform's secure generator.
    String.raw`\b(getrandom|fill_bytes|getRandomValues|OsRng)\b`,
  ].join("|"),
);
const SCANNED = [
  "crates/ncdb-core/src",
  "crates/ncdb-plugin/src",
  "crates/ncdb-relay/src",
  "crates/ncdb-relay-aws/src",
  "crates/ncdb-relay-lambda/src",
  "crates/nocentraldb/src",
  "crates/ncdb-relay-server/src",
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
    "crates/nocentraldb/src/account/handle.rs",
    "crates/nocentraldb/src/options.rs",
    "crates/ncdb-core/src/view/fold.rs",
    "crates/ncdb-core/src/view/mod.rs",
    "crates/nocentraldb/src/delete.rs",
    "crates/nocentraldb/src/browser/mod.rs",
    "crates/ncdb-relay-server/src/local.rs",
    "crates/ncdb-core/src/membership/person_keys.rs",
    "crates/ncdb-core/src/membership/resolve.rs",
    // Round 5: whole directories, and the files beside them.
    "crates/ncdb-core/src/membership/mod.rs",
    "crates/ncdb-core/src/view/schema.rs",
    "crates/ncdb-relay/src/sqlite.rs",
    "crates/nocentraldb/src/members/mod.rs",
    "crates/nocentraldb/src/mailbox/scanned.rs",
    "crates/nocentraldb/src/account/mod.rs",
    "crates/ncdb-relay-aws/src/keys.rs",
    "crates/ncdb-relay-aws/src/admission.rs",
    "crates/nocentraldb/src/encode.rs",
    "crates/nocentraldb/src/tx.rs",
    "crates/nocentraldb/src/object.rs",
    // Round 6.
    "crates/ncdb-relay-lambda/src/settings.rs",
    "crates/ncdb-relay-lambda/src/main.rs",
    "crates/nocentraldb/src/bridge/native.rs",
    "crates/nocentraldb/src/bridge/account.rs",
    "crates/nocentraldb/src/bridge/mod.rs",
    "crates/ncdb-relay-aws/src/pairing.rs",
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
