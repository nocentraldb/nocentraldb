# 2026-11-28 · NOC-569 · A lock refuses an edge that becomes a plain collection, as it refuses a collection that becomes an edge

- Decided by: coding agent (NOC-569)
- Why: Old clients would keep deriving the edge's ids from its ends while new ones draw random ids, so one pair could hold two objects; each refusal tells the developer to add a new collection and deprecate the old one.
- Instead of: Accepting the removal of `edge`, which RFC 0018 names neither way ("turning an existing collection into an edge, or changing its ends, is refused").
- Topics: rfc-0018, edges, model-lock, schema, rfc-0005
