---
type: internal
tickets: [NOC-851]
components: [core]
---
The core seals and opens a stored file in 64 KiB chunks under its own file key, and computes its file id from the 8 MiB parts' hashes (RFC 0003, "Sealed file"; RFC 0022); no SDK call uses it yet.
