# 2026-11-11 · NOC-230 · The relay refuses with `too_early` an erasure decision that finalizes less than 7 days after it accepted the shred

- Decided by: Carsten, 2026-11-11, on NOC-230 (decision 5: the relay may refuse an early finalize)
- Why: a thief's device belongs to the performer's account and could otherwise finalize at once, before the owner of the account can take the erasure back. The relay counts by its own clock from the time it accepted the shred, which its `log` table already keeps, and answers the new code `too_early`; the SDK keeps the change and pushes it again later. Recorded as a decision file by NOC-709; RFC 0007, "The errors" and "What the relay checks", carries it.
- Instead of: no gate at the relay, so the 7 days rest only on the performer's devices
- What this does not do: in island mode, without the relay, the 7 days rest on the device's own clock.
- Topics: relay, erasure, rfc-0007
