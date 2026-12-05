# 2026-12-05 · NOC-807 · A follower may receive a pairing request before the follow's `ok`, and the same request twice; a client keys requests by their id

- Decided by: Carsten, 2026-12-05, on NOC-807 (Option 1, comment 6a684d81)
- Why: Both relays list a follower before they answer `ok` and replay the open requests, so that no request posted in between is missed. A live request can therefore overtake the `ok`, and a request posted meanwhile can come twice (NOC-801). Both SDKs already keep an early request and replace a repeat by its id, so the order needs no promise.
- Instead of: promising the `ok` before any `pairing-request` by answering `ok` before listing the follower, which on AWS would leave a follow whose listing fails after its `ok` without a clean `unavailable` answer.
- Topics: relay, pairing, protocol, rfc-0019
