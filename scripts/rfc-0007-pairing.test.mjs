// Asserts that RFC 0007 states what RFC 0019's "Changes to the decided RFCs"
// lists for it (NOC-957): the pairing mailbox's messages with their keys,
// the two error codes, the checks in "What the relay checks", the mailbox's
// metadata in "What the relay sees", the backend interface and the AWS
// table `pairing`. The message types and error codes are read from the
// relay's code, so the text follows what main builds.
import assert from "node:assert/strict";
import { test } from "node:test";
import { read, section } from "./lib/rfc-text.mjs";

const RFC = "docs/rfc/0007-relay.md";
const WIRE = "crates/ncdb-relay/src/wire/pairing.rs";
const ERRORS = "crates/ncdb-relay/src/error.rs";

/** Every pairing message, by type and direction, with its keys after key 1, as RFC 0019 "In the protocol" gives them. */
const MESSAGES = [
  ["mailbox", "member → relay", "2 req, 3 identity"],
  ["mailbox", "relay → member", "2 req, 3 identity, 4 mailbox record"],
  [
    "follow-mailbox",
    "member → relay",
    "2 req, 3 certificate, 4 mailbox record",
  ],
  ["unfollow-mailbox", "member → relay", "2 req"],
  ["request-pairing", "member → relay", "2 req, 3 identity, 4 sealed"],
  ["wait-pairing", "member → relay", "2 req, 3 identity"],
  [
    "pairing-posted",
    "relay → member",
    "2 req, 3 request id, 4 until, 5 positions (absent until challenged)",
  ],
  [
    "pairing-request",
    "relay → member",
    "3 request id, 4 member id, 5 posted at, 6 until, 7 sealed",
  ],
  ["challenge-pairing", "member → relay", "2 req, 3 request id, 4 positions"],
  ["pairing-challenge", "relay → member", "3 request id, 4 positions"],
  [
    "answer-pairing",
    "member → relay",
    "2 req, 3 request id, 4 sealed (absent: declined)",
  ],
  ["send-pairing", "member → relay", "2 req, 3 member id, 4 sealed"],
  [
    "pairing-answer",
    "relay → member",
    "2 req (absent when sent live), 3 request id, 4 sealed (absent: declined)",
  ],
  ["pairing-closed", "relay → member", "3 request id, 4 reason"],
  ["pairing-status", "member → relay", "2 req, 3 request id"],
  ["withdraw-pairing", "member → relay", "2 req, 3 request id"],
];

/** The rows of every Markdown table in `text`, as arrays of trimmed cells, header and rule left out. */
const rows = (text) =>
  text
    .split("\n\n")
    .filter((block) => block.startsWith("|"))
    .flatMap((block) => block.split("\n").slice(2))
    .map((l) =>
      l
        .slice(1, -1)
        .split("|")
        .map((c) => c.trim().replaceAll("`", "")),
    );

test("RFC 0007 lists the keys of every pairing message, as RFC 0019 gives them", () => {
  const table = rows(section(read(RFC), "the-keys-of-each-message"));
  for (const [type, direction, keys] of MESSAGES) {
    const row = table.find((r) => r[0] === type && r[1] === direction);
    assert.ok(row, `${RFC} has no row for ${type}, ${direction}`);
    assert.equal(row[2], keys, `the keys of ${type}, ${direction}`);
  }
});

test("every pairing message the relay reads or writes has its row in RFC 0007", () => {
  const wire = read(WIRE);
  const types = new Set(
    [...wire.matchAll(/(?:=> |message\(\s*)"([a-z-]+)"/g)].map((m) => m[1]),
  );
  for (const reason of [
    "answered",
    "declined",
    "withdrawn",
    "lapsed",
    "challenged",
    "replaced",
  ]) {
    types.delete(reason);
  }
  assert.ok(types.size >= 13, `found only ${[...types]} in ${WIRE}`);
  const table = rows(section(read(RFC), "the-keys-of-each-message"));
  for (const type of types) {
    assert.ok(
      table.some((r) => r[0] === type),
      `${RFC} lists no message ${type}, which ${WIRE} carries`,
    );
  }
});

test("RFC 0007 has a section on the pairing mailbox with its limits and lifetime", () => {
  const text = section(read(RFC), "the-pairing-mailbox");
  assert.match(text, /317 sealed bytes and an answer 398/);
  assert.match(text, /Eight open requests and waits per mailbox/);
  assert.match(text, /One open request or wait per member/);
  assert.match(text, /\*\*10 minutes\*\*/);
  assert.match(
    text,
    /"answered"`, `"declined"`, `"withdrawn"`, `"replaced"`, `"lapsed"` or `"challenged"`/,
  );
  assert.match(text, /0019-pairing-through-the-relay\.md/);
});

test("RFC 0007's errors hold the two codes of the pairing mailbox, as the relay names them", () => {
  const text = section(read(RFC), "the-errors");
  const codes = rows(text).map((r) => r[0]);
  for (const code of ["unknown_mailbox", "unknown_request"]) {
    assert.match(
      read(ERRORS),
      new RegExp(`"${code}"`),
      `${ERRORS} names ${code}`,
    );
    assert.ok(codes.includes(code), `${RFC} has no row for ${code}`);
  }
});

test("RFC 0007's checks and what the relay sees name the pairing mailbox", () => {
  const checks = section(read(RFC), "what-the-relay-checks");
  assert.match(checks, /may follow an account's pairing mailbox/);
  assert.match(checks, /answer or decline comes from a device of the account/);
  assert.match(checks, /within the mailbox's limits/);
  const sees = section(read(RFC), "what-the-relay-sees");
  assert.match(sees, /\*\*Pairings through an account's mailbox\*\*/);
  assert.match(sees, /sealed pairing request or answer/);
});

test("RFC 0007's backend interface and AWS tables hold the pairing mailbox", () => {
  const backend = section(read(RFC), "the-backend-interface");
  assert.match(
    backend,
    /a backend trait of its own, `PairingStore`, beside `RelayStore`/,
  );
  assert.match(backend, /in the `connections` table on AWS/);
  assert.match(backend, /\| Pairing mailbox \|/);
  const tables = rows(section(read(RFC), "tables-and-keys"));
  const pairing = tables.find((r) => r[0] === "pairing");
  assert.ok(pairing, `${RFC} has no row for the table pairing`);
  // Main's table also keeps lookup items under keys of their own
  // (crates/ncdb-relay-aws/src/pairing.rs); the RFC names no key of them.
  assert.match(
    pairing[1],
    /^identity\b/,
    "the table pairing is keyed by identity",
  );
  assert.match(pairing[3], /lookup items/);
  assert.match(pairing[4], /partitioned by identity/);
  assert.match(pairing[4], /time-to-live/);
  const connections = tables.find((r) => r[0] === "connections");
  assert.match(connections[4], /records the mailbox the connection follows/);
});
