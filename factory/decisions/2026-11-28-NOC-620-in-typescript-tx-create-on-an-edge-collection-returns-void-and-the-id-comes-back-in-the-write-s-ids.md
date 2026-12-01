# 2026-11-28 · NOC-620 · In TypeScript, tx.create on an edge collection returns void, and the id comes back in the write's ids

- Decided by: Carsten, 2026-11-28 (NOC-620)
- Why: The core derives an edge's id from its ends, and the SDK has no SHA-256 it could run at once on the main thread; an app finds an edge by its ends through the end indexes and rarely needs its id.
- Instead of: A pinned hashing dependency in the SDK, or a SHA-256 written by hand, so that tx.create could return the id.
- Topics: rfc-0018, edges, ids, public-api, typescript, rfc-0009
