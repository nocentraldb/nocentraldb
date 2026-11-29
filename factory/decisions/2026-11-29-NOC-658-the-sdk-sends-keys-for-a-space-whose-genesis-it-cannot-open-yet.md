# 2026-11-29 · NOC-658 · The SDK sends keys for a space whose genesis it cannot open yet

- Decided by: coding agent, NOC-658, accepted by pm
- Why: RFC 0007 says a member sends `keys` before its first pull of a space it holds no space key for. A copy that cannot open its genesis's `model.id` holds no key that opens the space, whatever its cursor, so the SDK asks then, also after a reconnect in the middle of a join.
- Instead of: asking only while the cursor is 0, which leaves a join that an older relay or a lost connection interrupted to wait for the pull; asking for every space on every connection, which reads every log's control changes again for nothing.
- Topics: sdk, sync, rfc-0007
