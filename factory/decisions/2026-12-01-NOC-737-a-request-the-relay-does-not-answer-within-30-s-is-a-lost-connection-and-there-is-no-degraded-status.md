# 2026-12-01 · NOC-737 · A request the relay does not answer within 30 s is a lost connection, and there is no status between connected and offline

- Decided by: Carsten, 2026-12-01 (NOC-737, comment 9df4a0f9, agreeing with pm's recommendation)
- Why: a stalled connection, whose packets are dropped and which nobody closes, kept the SDK reporting `connected` while its unconfirmed changes grew, until the operating system or API Gateway closed it many minutes later. Every request, `push`, `pull`, `subscribe`, `keys` and `ping`, now counts as a lost connection when no answer has come 30 s after it was sent, the idle ping included. The SDK then closes the socket, reports the connection as offline, and reconnects with its backoff. Apps already handle offline, so no new status is added.
- Instead of: a bound that follows the median round trip; a "degraded" status between connected and offline, which every app would have to learn.
- Topics: rfc-0007, rfc-0009, liveness, sync, sdk-rust, sdk-ts
