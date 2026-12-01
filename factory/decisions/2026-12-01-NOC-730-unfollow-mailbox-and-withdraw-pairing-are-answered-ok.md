# 2026-12-01 · NOC-730 · `unfollow-mailbox` and `withdraw-pairing` are answered with `ok {req}`

- Decided by: coding agent, NOC-730; told to pm, since RFC 0019's flows draw no answer for them
- Why: `withdraw-pairing` can fail with `unknown_request`, so its success needs an answer too. `unfollow-mailbox` answers `ok` so that a device knows no `pairing-request` follows after that answer, as `follow-mailbox`'s `ok` marks where they begin.
- Instead of: no answer, as RFC 0007's `unsubscribe` has none.
- Topics: relay, pairing, wire
