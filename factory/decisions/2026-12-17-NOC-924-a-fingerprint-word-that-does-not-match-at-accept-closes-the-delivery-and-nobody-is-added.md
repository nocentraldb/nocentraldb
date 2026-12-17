# 2026-12-17 · NOC-924 · A fingerprint word that does not match at `accept` fails with `invalidValue` naming its position and closes the delivery; nobody is added

- Decided by: pm, 2026-12-17, on the design review of #737 (round 5)
- Why: if a word does not match, `accept` fails with `invalidValue` naming the position, and the delivery is closed. Nobody is added, and the inviter must invite again. So each delivery allows exactly one word check.
- Instead of: the delivery staying open for a corrected answer, as a pairing request's `accept` does (RFC 0019).
- Topics: rfc-0023, invitations, membership, sdk
