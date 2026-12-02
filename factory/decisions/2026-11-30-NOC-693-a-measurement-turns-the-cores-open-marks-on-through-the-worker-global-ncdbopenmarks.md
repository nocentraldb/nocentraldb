# 2026-11-30 · NOC-693 · A measurement turns the core's open marks on through the worker global `__ncdbOpenMarks`, which the SDK never sets

- Decided by: coding agent, NOC-693
- Why: the time of each step of an open can be measured in a real browser against the shipped build. Only a probe sets the global, so the core pays only a lookup per step.
- Instead of: a temporary patch per measurement, or a build flag that makes the measured build differ from the shipped one
- Topics: performance, browser, measurement, core, impl

`ncdb_core::open_marks::mark(name)` names a step of an open, never content. It pushes `[name, performance.now()]` onto the worker's `__ncdbOpenMarks` when that global is an array. Natively it records only inside `open_marks::recorded`, which tests use to see which steps an open ran. `scripts/sdk-browser/measure-reopen.mjs` sets the array in its copy of `worker.js`. The SDK, its docs and its public API never name the global.
