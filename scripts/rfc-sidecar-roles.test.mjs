// The coder role and docs/rfc/README.md say the same about an RFC that has
// no sidecar yet: it gets one for the sections a change touches, not for its
// whole text (Carsten, 2026-12-01, NOC-712; NOC-869).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const rule =
  "An RFC that has no sidecar yet gets one for the sections the change touches, not for its whole text";

test("docs/rfc/README.md gives an RFC without a sidecar one for the sections a change touches", () => {
  assert.ok(read("docs/rfc/README.md").includes(rule));
});

test("the coder role says the same as docs/rfc/README.md", () => {
  assert.ok(read("factory/roles/coder.md").includes(rule));
});
