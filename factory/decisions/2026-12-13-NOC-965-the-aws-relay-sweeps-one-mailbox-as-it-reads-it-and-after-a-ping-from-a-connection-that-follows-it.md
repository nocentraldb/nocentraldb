# 2026-12-13 · NOC-965 · The AWS relay sweeps one mailbox's lapsed requests as it reads that mailbox, and after a ping from a connection that follows it

- Decided by: coding agent, NOC-965
- Why: no timer runs between Lambda invocations, and the sweep before each pairing call scanned the whole `pairing` table, so a follower heard `"lapsed"` only when someone paired again. A follower's idle connection pings every 5 minutes (RFC 0007, "Liveness"), so sweeping the followed mailbox after that ping tells it within 5 minutes, and sweeping by one mailbox's partition keeps each call's cost apart from the table's size. The backend interface gains `sweep_mailbox(identity, now)` for it. The cost is one read of `connections` per `ping`, which waits on the owner in NOC-967.
- Instead of: an EventBridge schedule each minute, which would scan the table every minute, also while nobody pairs, and changes the stack; or keeping the follow on the connection's own item, which saves the read per ping but changes the `connections` format.
- Topics: relay, pairing, aws, rfc-0007
