// RFC 0003 carries the formats RFC 0019 adds to it (NOC-956): the mailbox
// seed and key, the mailbox record and the `info` labels of the pairing
// request and answer join "Formats of what keys sign and derive", and the
// fingerprint's words join "Account fingerprint". Each label is checked
// against the constant the core builds on main, so the text says what ships.
import assert from "node:assert/strict";
import { test } from "node:test";
import { read, section } from "./lib/rfc-text.mjs";

const rfc0003 = () => read("docs/rfc/0003-keys-and-cryptography.md");
const seal = () => read("crates/ncdb-core/src/mailbox/seal.rs");
const record = () => read("crates/ncdb-core/src/mailbox.rs");

/** The byte string a Rust constant `name` holds, as `b"..."`. */
const constant = (source, name) => {
  const m = source.match(
    new RegExp(`${name}: &(?:'static )?\\[u8\\] = b"([^"]+)"`),
  );
  assert.ok(m, `no constant ${name}`);
  return m[1];
};

test("RFC 0003 derives the mailbox seed and key with the core's label", () => {
  const part = section(rfc0003(), "pairing-mailbox-key");
  const label = constant(seal(), "MAILBOX_KEY_CONTEXT");
  assert.equal(label, "nocentraldb/pairing-mailbox-key");
  assert.match(
    part,
    /mailbox seed += HKDF-SHA256\(ikm = the account key's 32-byte Ed25519 seed, salt = none,/,
  );
  assert.ok(part.includes(`info = "${label}")`), "the seed's info label");
  assert.match(
    part,
    /mailbox key += DeriveKeyPair\(mailbox seed\) of the HPKE KEM DHKEM\(X25519, HKDF-SHA256\)/,
  );
  assert.match(part, /RFC 9180, section 7\.1\.3/);
});

test("RFC 0003 defines the mailbox record the account key signs, with the core's context", () => {
  const part = section(rfc0003(), "mailbox-record");
  const context = constant(record(), "CONTEXT");
  assert.equal(context, "nocentraldb/pairing-mailbox");
  assert.match(part, /mailbox record \(CBOR map, canonical\)/);
  assert.match(part, /1 statement +map, the account key statement/);
  assert.match(
    part,
    /2 mailbox key +32 bytes, the mailbox key's X25519 public key/,
  );
  assert.match(
    part,
    /3 signature +64 bytes: the account key that key 1 names signs/,
  );
  assert.ok(
    part.includes(`H("${context}" || canonical map of keys 1 and 2)`),
    "the record's signed input",
  );
});

test("RFC 0003 seals a pairing request and answer under the core's info labels and sizes", () => {
  const part = section(rfc0003(), "pairing-request-and-answer");
  const request = constant(seal(), "REQUEST_CONTEXT");
  const answer = constant(seal(), "ANSWER_CONTEXT");
  assert.ok(
    part.includes(
      `info       = "${request}" || recovery key (32 bytes) || statement number (8 bytes, big-endian)`,
    ),
    "the request's info",
  );
  assert.ok(
    part.includes(
      `info       = "${answer}" || recovery key (32 bytes) || new device's member id (32 bytes)`,
    ),
    "the answer's info",
  );
  assert.match(record(), /SEALED_REQUEST: usize = 317;/);
  assert.match(record(), /SEALED_ANSWER: usize = 398;/);
  assert.match(part, /zero bytes up to 269 bytes/);
  assert.match(part, /zero bytes up to 350 bytes/);
  assert.match(part, /317 bytes/);
  assert.match(part, /398 bytes/);
});

test("RFC 0003's account fingerprint shows as 32 words of the PGP word list beside its digits", () => {
  const part = section(rfc0003(), "account-fingerprint");
  assert.match(part, /PGP word list/);
  assert.match(part, /32 words/);
  assert.match(part, /eight blocks of four/);
  assert.match(part, /two-syllable/);
  assert.match(part, /three-syllable/);
  assert.match(part, /vectors\/0019/);
});
