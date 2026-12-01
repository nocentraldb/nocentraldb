// NOC-705: long/writeCost.e2e.test.mjs judges whether a write's cost grows
// with the number of objects from wall-clock times on a shared runner. A
// load spike on the runner must not read as growth, and a cost that grows
// as a pass over the log makes it grow must still fail.
import assert from "node:assert/strict";
import { test } from "node:test";
import { FACTOR, flat, grows, windowCost } from "./sdk-browser/writeCost.mjs";

/** A window of 20 chunk means, each `ms` a write. */
const window = (ms) => Array.from({ length: 20 }, () => ms);

test("a window's cost is not moved by a load spike over a few of its chunks", () => {
  const late = [...window(5.2).slice(4), 30, 30, 30, 30];
  assert.equal(windowCost(late), 5.2);
  assert.ok(flat(window(5), late));
});

test(`a late window up to ${FACTOR} times the early one is flat, beyond it not`, () => {
  assert.ok(flat(window(5), window(7.4)));
  assert.ok(!flat(window(5), window(7.6)));
});

test("a late window slowed all through by load does not fail when the re-measured one is flat", () => {
  assert.equal(grows(window(5.41), [window(10.03), window(5.6)]), false);
});

test("a write that grows with the objects fails, measured again too", () => {
  // A pass over the log doubled the cost from 4,000 to 20,000 objects
  // (NOC-439); the re-measured window lies further on, so it costs more.
  assert.equal(grows(window(5), [window(10), window(11)]), true);
  const spiky = [...window(10).slice(2), 2, 2];
  assert.equal(grows(window(5), [spiky, window(11)]), true);
});

test("a late window that is flat at once needs no re-measurement", () => {
  assert.equal(grows(window(5), [window(5.5)]), false);
});
