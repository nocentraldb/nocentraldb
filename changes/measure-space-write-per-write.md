---
type: internal
tickets: [NOC-855]
components: [sdk-rust, sdk-ts]
---
The example `space_memory` and `scripts/sdk-browser/measure-space.mjs` time each write after a space opens again, and report the first write on its own and the rate over each hundred after it.
