# 2026-12-06 · NOC-815 · `space.compare` answers `"unknown"` when this copy cannot decide

- Decided by: Carsten, 2026-12-06, NOC-815 Q3
- Why: a version can name a change this copy does not hold yet, for example one stored by a member whose copy was ahead, or the walk can reach a gap. A fifth answer, `"unknown"` (`Order::Unknown` in Rust), tells the app to compare again after sync.
- Instead of: answering `"concurrent"` from what the copy holds, which can wrongly say that two results each miss the other's changes; throwing an error.
- Topics: rfc-0009, sdk-api
