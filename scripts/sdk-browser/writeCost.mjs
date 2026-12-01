// How long/writeCost.e2e.test.mjs judges whether a write's cost grows with
// the number of objects (NOC-439, NOC-705). The test times a window of
// writes in chunks and takes the mean of each chunk. Wall-clock times on a
// shared runner are noisy, so:
//
// - a window's cost is the median of its chunk means: load that slows a
//   few chunks, up to half of them, does not move it, while a cost that
//   grows with the objects moves every chunk;
// - a late window that is not flat is measured once more, after more
//   writes, and the test fails only when that one is not flat either. Load
//   that slowed a whole window rarely slows the next one as well, while a
//   cost that grows with the objects is higher still there.

/** How many times the late window's cost may be the early window's. */
export const FACTOR = 1.5;

/** How many times a late window that is not flat is measured again. */
export const REMEASURES = 1;

const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
};

/** A window's cost: the median of its chunk means, in ms a write. */
export const windowCost = (chunks) => median(chunks);

/**
 * Whether a write costs about the same late as early: `early` and `late`
 * are the chunk means of the early and the late window.
 */
export const flat = (early, late) =>
  windowCost(late) <= windowCost(early) * FACTOR;

/**
 * Whether a write's cost grows with the objects: `lates` holds the late
 * window and the windows measured after it, at most REMEASURES of them,
 * and none of them is flat against the early one.
 */
export const grows = (early, lates) => {
  if (lates.length < 1 || lates.length > 1 + REMEASURES) {
    throw new Error(
      `grows takes the late window and up to ${REMEASURES} more, not ${lates.length}`,
    );
  }
  return lates.every((late) => !flat(early, late));
};
