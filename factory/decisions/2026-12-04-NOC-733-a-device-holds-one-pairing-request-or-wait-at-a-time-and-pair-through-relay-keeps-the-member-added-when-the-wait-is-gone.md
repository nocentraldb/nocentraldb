# 2026-12-04 · NOC-733 · A device holds one pairing request or wait at a time, and `pairThroughRelay` keeps the new member in the spaces when the wait is gone

- Decided by: pm, 2026-12-04, on NOC-733 (neither adds a name, a format or a code)
- Why: The first applies NOC-744's rule for requests to waits: the relay refuses a second one with `rate_limited`, which the SDK reports as `notAllowed`, so the app sees the same code, only before anything reaches the relay. The second keeps RFC 0019's step order (pair, then send), as `accept` and `pair` already behave; the member added holds no key the new device can use without the answer.
- Instead of: letting a wait reach the relay while a request or wait is open; checking that the new device waits before pairing it, which needs a message the relay protocol does not have.
- Topics: sdk, pairing, rfc-0019
