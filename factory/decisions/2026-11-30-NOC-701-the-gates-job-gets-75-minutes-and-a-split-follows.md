# 2026-11-30 · NOC-701 · The gates job gets 75 minutes, and a split into parallel jobs follows

- Decided by: owner (NOC-701, 2026-11-30, agreeing with pm's recommendation)
- Why: a change that rebuilds the whole workspace with a cold cache (a version raise, the root manifests) ran past `gates`' 45 minutes three times on 2026-11-30, and a cancelled job saves no cache, so a re-run starts cold again. 75 minutes unblocks #585 at once.
- Instead of: splitting `gates` into parallel jobs now (it follows as its own ticket), or saving the Cargo cache on cancel.
- Topics: ci, gates
