# 2026-11-28 · NOC-639 · After a `compacted` answer, the SDK asks the relay for that space again only once the database is opened again, and the error stays `compacted` until then

- Decided by: Carsten (2026-11-28, NOC-639, A)
- Why: a launch client cannot fetch the archive, so asking again only repeats the same answer, and an upgrade that can fetch it reopens the database anyway.
- Instead of: asking again at the slowest backoff, every 2 minutes per compacted space, or also on `db.sync.pause()` and `resume()`.
- What this changes: the space leaves pull, push and subscribe for the rest of the run, its cursor stays, and `SyncStatus.error` stays `compacted` the way `not_member` stays; every other space keeps syncing.
- Topics: sync, compaction, rfc-0009, rfc-0007, errors
