// RFC 0019's status says what main builds of it and in which release line,
// and names the follow-up tickets still open (NOC-882): the fingerprint's
// words and the relay's mailbox on SQLite came with 0.3, the mailbox on AWS
// and both new pairing ways in both SDKs with 0.4. The guides (NOC-918) and
// the changes to RFC 0009 (NOC-747) and RFC 0010 (NOC-725) are still open.
import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "./lib/rfc-text.mjs";

const RFC = "docs/rfc/0019-pairing-through-the-relay.md";
const status = () =>
  read(RFC)
    .split("\n")
    .find((line) => line.startsWith("**Status.**"));

test("RFC 0019's status no longer says nothing of it is built", () => {
  assert.doesNotMatch(status(), /[Nn]othing of it is built/);
});

test("RFC 0019's status names the release lines that build it", () => {
  assert.match(status(), /in the 0\.3 line/);
  assert.match(status(), /in the 0\.4 line/);
});

test("RFC 0019's status names the follow-up tickets still open", () => {
  for (const ticket of ["NOC-918", "NOC-747", "NOC-725"]) {
    assert.match(status(), new RegExp(`\\b${ticket}\\b`));
  }
});
