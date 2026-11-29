// The dedicated worker of the through-index measurement (NOC-570): it
// loads the harness (crates/ncdb-core/examples/through_cost.rs, built by
// measure.mjs), runs its steps in the order its `main` runs them
// natively, and times each with performance.now().
import init, * as harness from "./pkg/through_cost.js";

const PATH = "/through-cost.sqlite";

/** How long `step` takes, in milliseconds. */
const time = (step) => {
  const start = performance.now();
  step();
  return performance.now() - start;
};

/** The median time of `runs` runs of `step`, each given its run. */
const median = (runs, step) => {
  const times = [];
  for (let run = 0; run < runs; run++) times.push(time(() => step(run)));
  times.sort((a, b) => a - b);
  return times[Math.floor(times.length / 2)];
};

const measure = async () => {
  await init();
  const storage = await harness.install();
  harness.open(PATH, false);
  harness.fill();
  harness.close();
  const before = harness.size(PATH);
  const fillMs = time(() => harness.open(PATH, true));
  harness.close();
  const after = harness.size(PATH);
  const openMs = time(() => harness.open(PATH, true));
  const [hub, pair, lone] = harness.projects();
  const change = (n) => (run) => harness.change(n, 2000 + run);
  const result = {
    storage,
    filings: harness.filings(),
    foldNoFilingsMs: median(51, change(lone)),
    foldTwoFilingsMs: median(51, change(pair)),
    foldHubMs: median(11, change(hub)),
    pageMs: median(51, () => harness.page()),
    walkMs: median(51, () => harness.walk()),
    plans: harness.plans(),
    bytesPerFiling: (after - before) / harness.filings(),
    fillMs,
    openMs,
  };
  harness.close();
  return result;
};

self.onmessage = () => {
  measure().then(
    (ok) => self.postMessage({ ok }),
    (error) => self.postMessage({ error: String(error?.message ?? error) }),
  );
};
