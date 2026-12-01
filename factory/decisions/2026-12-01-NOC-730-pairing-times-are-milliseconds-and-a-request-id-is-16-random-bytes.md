# 2026-12-01 · NOC-730 · A pairing message's `posted at` and `until` are milliseconds since the Unix epoch, and a request id is 16 random bytes

- Decided by: coding agent, NOC-730, as the default the owner decides on NOC-738
- Why: The owner's decision is pending on NOC-738, which recommends this choice. RFC 0007 already gives `accepted at` in milliseconds by the relay's clock, and a 16-byte random id is the length of an upload id and a relay epoch. A request id that is not 16 bytes is `malformed`.
- Instead of: seconds, as an admission's `until` uses, or a 32-byte id.
- Topics: relay, pairing, wire
