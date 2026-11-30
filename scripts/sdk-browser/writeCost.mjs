// How long/writeCost.e2e.test.mjs judges whether a write's cost grows with
// the number of objects (NOC-439). The test times the writes of a window;
// a window's cost is the mean of its writes.

/** How many times the late window's cost may be the early window's. */
export const FACTOR = 1.5;

const mean = (values) => values.reduce((sum, v) => sum + v, 0) / values.length;

/** A window's cost: the mean of its chunk means, in ms a write. */
export const windowCost = (chunks) => mean(chunks);

/**
 * Whether a write costs about the same late as early: `early` and `late`
 * are the chunk means of the early and the late window.
 */
export const flat = (early, late) =>
  windowCost(late) <= windowCost(early) * FACTOR;

/**
 * Whether a write's cost grows with the objects: the late windows, as
 * measured, are not flat against the early one. Only the first counts.
 */
export const grows = (early, lates) => !flat(early, lates[0]);
