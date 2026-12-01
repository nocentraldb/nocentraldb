---
type: internal
tickets: [NOC-714]
components: [core]
---
CI runs the gate in three parallel jobs (ncdb-core's native suites, its wasm suites, and everything else), collected by the required check `gates`, so a pull request's gate finishes sooner; `pnpm gates` still runs everything.
