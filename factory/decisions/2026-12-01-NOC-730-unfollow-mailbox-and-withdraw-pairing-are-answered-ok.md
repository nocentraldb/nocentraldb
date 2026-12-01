# 2026-12-01 · NOC-730 · `unfollow-mailbox` and `withdraw-pairing` are answered with `ok {req}`

- Decided by: coding agent, NOC-730, as the default the owner decides on NOC-738
- Why: The owner's decision is pending on NOC-738, which recommends this choice. `withdraw-pairing` can fail with `unknown_request`, so its success needs an answer too. `unfollow-mailbox` answers `ok` so that a device knows no `pairing-request` follows after that answer, as `follow-mailbox`'s `ok` marks where they begin.
- Instead of: no answer, as RFC 0007's `unsubscribe` has none.
- Topics: relay, pairing, wire
