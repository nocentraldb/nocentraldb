// How long/catchUp.e2e.test.mjs judges a catch-up (NOC-755, NOC-1109).
// A fixed time limit measured the runner as much as the product: on a
// runner two to four times slower than usual, 5,000 changes took 25.5 s
// against 6 to 8 s on the same head. So the test sets the catch-up time in
// relation to a piece of work on the same machine in the same run: the
// first device's own writes of those 5,000 objects, one write each, each
// committed to OPFS (catchUp.mjs). It fails when catch-up takes more than
// LIMIT times the write time.
//
// What that does and does not catch:
//
// - On a slow runner the writes slow down more than catching up does, so
//   the ratio falls: a slow machine does not fail the test. The price is
//   on Chromium: there a catch-up twice as slow can pass on the slowest
//   runners (ratio 0.120 doubled is 0.240, under 0.30); it fails at the
//   mean ratio and above, so a real doubling shows within a few runs.
// - Faster writes raise the ratio although catching up is no slower; the
//   failure message says so, with both times.
// - A slowdown that hits writes and catch-up equally, the storage layer
//   for instance, leaves the ratio alone and is not caught here; only
//   CEILING, the ticket's minute for 5,000 changes, catches it, and only
//   when it is large.
//
// The ratio, catch-up time over write time, in six CI runs per engine on
// #956 (ubuntu-latest, 2027-01-01): catch-up alone spread 1.7 to 2.5
// times, the ratio 1.16 times in Firefox and WebKit, 1.72 times in
// Chromium, where the slowest runners give the lowest ratios. Each limit
// is about 1.45 times the highest ratio seen.

/** The ratios of the six CI runs per engine, and their mean. */
export const SEEN = {
  chromium: {
    ratios: [0.186, 0.206, 0.163, 0.177, 0.157, 0.12],
    mean: 0.168,
  },
  firefox: {
    ratios: [0.096, 0.096, 0.102, 0.111, 0.102, 0.111],
    mean: 0.103,
  },
  webkit: {
    ratios: [0.182, 0.212, 0.199, 0.215, 0.21, 0.184],
    mean: 0.2,
  },
};

/** The most catch-up time may be, as a multiple of the write time. */
export const LIMIT = { chromium: 0.3, firefox: 0.16, webkit: 0.3 };

/** The longest a catch-up of 5,000 changes may take in any case, in ms. */
export const CEILING = 60_000;

const seconds = (ms) => `${(ms / 1000).toFixed(1)} s`;

/**
 * Judges one catch-up in `engine`: `lastMs` until the last change was
 * readable, `writeMs` the first device's writes. Returns null when it
 * passes, else the reason, with both times, the ratio and the limit.
 */
export const judge = (engine, { lastMs, writeMs }) => {
  if (lastMs > CEILING) {
    return `5,000 changes took ${seconds(lastMs)}, over the ceiling of ${seconds(CEILING)} (the writes took ${seconds(writeMs)})`;
  }
  const ratio = lastMs / writeMs;
  const limit = LIMIT[engine];
  if (ratio <= limit) return null;
  return (
    `catch-up ${seconds(lastMs)}, writes ${seconds(writeMs)}: ratio ${ratio.toFixed(3)}, over the limit ${limit.toFixed(2)} in ${engine}. ` +
    "Catching up got slower against this machine's writes, or the writes got faster: faster writes raise the ratio too."
  );
};
