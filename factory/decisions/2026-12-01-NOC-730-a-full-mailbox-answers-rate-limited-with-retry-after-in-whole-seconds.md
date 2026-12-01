# 2026-12-01 · NOC-730 · A full mailbox answers `rate_limited` with RFC 0007's retry after, in whole seconds rounded up, and a busy member without one

- Decided by: coding agent, NOC-730
- Why: RFC 0019 gives a ninth request or wait "the time until the oldest one lapses", and RFC 0007's error map carries that time at key 4, in seconds. Rounding up means a retry at that time finds the place free. A member that already has an open request or wait gets no retry after, because its own request or wait decides when it may post again.
- Instead of: milliseconds at key 4, or a retry after for a busy member too.
- Topics: relay, pairing, wire
