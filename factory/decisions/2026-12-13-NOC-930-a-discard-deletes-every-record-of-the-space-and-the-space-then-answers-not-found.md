# 2026-12-13 · NOC-930, NOC-787 · A discard deletes every record the core keeps of the space, overwritten, and the space then leaves `db.spaces.list()` and answers `notFound`

- Decided by: Carsten, 2026-12-13, on NOC-930 (comment a3e9e255: "Ich stimme allen Empfehlungen zu"), accepting recommendation A of Q6
- Why: the owner accepted recommendation A: it deletes the log, the view rows, the key generations, the indexes, the space's stored files and every other record the core keeps of the space. Deleted rows are overwritten and the WAL is truncated, as after a shred. The space then leaves `db.spaces.list()`, and its handle and `db.spaces.get` answer `notFound`. This changes NOC-706's "stays listed with no role" for a discarded space.
- Instead of: the space staying listed with no role and a flag `discarded: true`.
- Topics: rfc-0009, local-view, sdk-ts, sdk-rust
- Context: this changes the "stays listed with no role" of 2026-11-30-NOC-706-a-space-the-member-is-removed-from-before-it-opens-leaves-db-spaces.md for a discarded space.
