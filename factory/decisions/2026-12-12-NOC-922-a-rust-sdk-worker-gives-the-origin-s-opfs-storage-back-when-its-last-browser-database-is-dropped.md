# 2026-12-12 · NOC-922 · A Rust SDK worker gives the origin's OPFS storage back when its last browser database is dropped

- Decided by: Carsten, 2026-12-12, on NOC-922 (Q3 B, as recommended by pm)
- Why: every browser database of an origin shares the SDK's storage on OPFS, those of the TypeScript SDK included, and the Rust SDK has no tab handover. A worker holds that storage while a browser database of it is open, and gives it back when the last `Db` handle of its last browser database is dropped, so another tab can open once the first has closed its database. While the storage is held, an open or a delete in another tab of the origin fails with `storageFailed`, whichever database it names.
- Instead of: holding the storage until the worker ends (A), so another tab can open only after the first tab's worker is gone.
- Topics: sdk-rust, browser, storage, tabs, rfc-0009
