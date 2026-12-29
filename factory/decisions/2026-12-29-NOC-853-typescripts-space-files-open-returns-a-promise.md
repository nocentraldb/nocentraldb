# 2026-12-29 · NOC-853 · TypeScript's space.files.open returns a Promise

- Decided by: Carsten, 2026-12-29, on NOC-853: "Ich stimme den Empfehlungen zu"
- Why: Every call of the TypeScript SDK goes to its core in the worker or in the Tauri process, so `space.files.open` answers asynchronously; it still answers from the member's copy and never waits for the network. RFC 0009's "Files" shows `await space.files.open(...)` and says so.
- Instead of: a copy of every stored file's state in the page, kept current by events, so that `open` could answer synchronously.
- Topics: rfc-0009, files
