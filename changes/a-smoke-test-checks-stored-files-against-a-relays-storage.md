---
type: internal
tickets: [NOC-1011]
components: [sdk-rust]
---
A smoke test moves one stored file through a relay's file storage, with a refused wrong checksum, a CORS preflight and a ranged download, against the local relay on every gate and against a deployed relay when asked.
