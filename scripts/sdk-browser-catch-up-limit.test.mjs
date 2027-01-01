// NOC-1109: long/catchUp.e2e.test.mjs judges catch-up time against the
// first device's write time in the same run, so that a slow runner does
// not fail it. A catch-up twice as slow must still fail at each engine's
// mean ratio, and every ratio the six CI runs showed must pass.
import assert from "node:assert/strict";
import { test } from "node:test";
import { CEILING, judge, LIMIT, SEEN } from "./sdk-browser/catchUpLimit.mjs";

/** A measurement whose catch-up is `ratio` times its 30 s of writes. */
const at = (ratio, writeMs = 30_000) => ({ lastMs: ratio * writeMs, writeMs });

for (const engine of ["chromium", "firefox", "webkit"]) {
  test(`${engine}: every ratio the six CI runs showed passes`, () => {
    for (const ratio of SEEN[engine].ratios) {
      assert.equal(judge(engine, at(ratio)), null, `ratio ${ratio}`);
    }
  });

  test(`${engine}: a catch-up twice as slow fails at the mean ratio`, () => {
    const message = judge(engine, at(2 * SEEN[engine].mean));
    assert.match(message, /catch-up \d+\.\d s/);
    assert.match(message, /writes \d+\.\d s/);
    assert.match(message, /ratio \d\.\d{3}/);
    assert.match(message, new RegExp(`limit ${LIMIT[engine].toFixed(2)}`));
    assert.match(message, /faster writes raise the ratio too/);
  });
}

test("the ratio is what counts, not the machine: a runner four times slower passes", () => {
  const slow = { lastMs: 4 * 0.2 * 20_000, writeMs: 4 * 20_000 };
  assert.equal(judge("chromium", slow), null);
});

test(`a catch-up over ${CEILING / 1000} s fails whatever the writes took`, () => {
  const message = judge("chromium", { lastMs: CEILING + 1, writeMs: 1e9 });
  assert.match(message, /5,000 changes took 60\.0 s/);
});
