# 2026-12-13 · NOC-927 · RFC 0019 says what the check of the scanned device stops and what it does not

- Decided by: pm, 2026-12-13, on NOC-942 (Q3 A), under the owner's standard of 2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md (as simple for the user and as secure as Face ID)
- Why: The relay takes the answer only while the scanned member waits for this account, which stops a code scanned by mistake. It does not stop a code someone planted for a device of theirs that also waits, since any authenticated connection may wait for any account it names; against that, only the scan itself protects. Saying both lets a developer see what the check is worth.
- Instead of: naming only what the check stops, which reads as if it stopped a planted code too.
- Topics: pairing, rfc-0019
