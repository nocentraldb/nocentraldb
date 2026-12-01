# 2026-12-01 · NOC-730 · A pairing message's `posted at` and `until` are milliseconds since the Unix epoch, and a request id is 16 random bytes

- Decided by: Carsten, 2026-12-01, on NOC-738, as the coding agent proposed (NOC-730)
- Why: RFC 0007 already gives `accepted at` in milliseconds by the relay's clock, and a 16-byte random id is the length of an upload id and a relay epoch. A request id that is not 16 bytes is `malformed`.
- Instead of: seconds, as an admission's `until` uses, or a 32-byte id.
- Topics: relay, pairing, wire
