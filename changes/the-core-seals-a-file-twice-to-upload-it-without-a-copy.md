---
type: internal
tickets: [NOC-1084]
components: [core]
---
The core seals a stored file twice, so that a browser can upload a file above its cache limit without a sealed copy (RFC 0022, "Large files in a browser"): a first pass learns the id, the part hashes and each chunk's nonce, and a second pass seals again with those nonces and hands out each part only once its hash matches the first pass; no SDK uses it yet. New core text, not shown to a developer today: `core.fileChangedBetweenPasses`.
