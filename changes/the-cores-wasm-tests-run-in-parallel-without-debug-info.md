---
type: internal
tickets: [NOC-629]
components: [core]
---
The core's wasm32 test gate runs its test binaries in parallel, built in a new test-only Cargo profile `wasm-test` without debug info; release builds are unchanged.
