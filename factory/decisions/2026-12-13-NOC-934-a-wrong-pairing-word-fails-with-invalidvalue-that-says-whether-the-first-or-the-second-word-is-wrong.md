# 2026-12-13 · NOC-934 · A wrong pairing word fails with `invalidValue` that says whether the first or the second word is wrong

- Decided by: Carsten, 2026-12-13, NOC-934 (R ×16, under 2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: the `invalidValue` error says whether the first or the second word is wrong. It never names the word or its position in the fingerprint.
- Instead of: naming the word's position in the fingerprint, as before (NOC-607).
- Topics: rfc-0019, pairing
