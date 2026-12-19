# 2026-12-13 · NOC-930, NOC-787 · The automatic discard also takes a confirmed leave, `not_member`, unconfirmed changes and a space removed while joining

- Decided by: Carsten, 2026-12-13, on NOC-930 (comment a3e9e255: "Ich stimme allen Empfehlungen zu"), accepting recommendation A of Q5
- Why: the owner accepted recommendation A: it also discards a space this member left, once the leave is confirmed. It accepts the relay's `not_member` as well as `removed_member`. It deletes every unconfirmed change, as `discardUnconfirmed: true` would. It also discards a space removed while it was still joining. RFC 0007's `removed_member` row, the one that says the member "keeps its local copy (RFC 0003)", gains "unless the app opened the database with `discardWhenRemoved`". The `not_member` row says nothing about the copy and stays as it is.
- Instead of: discarding only after `removed_member`, and waiting while the copy holds unconfirmed changes inside the cutoff.
- Topics: rfc-0009, rfc-0007, sdk-ts, sdk-rust
