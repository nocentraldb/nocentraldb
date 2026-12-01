# 2026-12-01 · NOC-732 · The sync session carries the pairing mailbox's messages: a call queues its message, the session sends it with the next request id and hands the answer back by that id, and a message a lost connection took with it is queued again for the next session

- Decided by: coding agent, NOC-732
- Why: The device already holds one authenticated connection to the relay; a second one per pairing would authenticate again and double what the relay sees. Queuing again keeps a call from failing for a dropped connection; the relay answers a repeated answer or withdrawal with `unknown_request`, which the SDK reports as `pairingExpired`.
- Instead of: a connection of its own for pairing, or failing the call when the connection drops.
- Topics: sdk, pairing, relay
