# 2026-12-17 · NOC-934 · A follower may decline a pairing request no device challenged, and only the challenger answers it or declines a challenged one

- Decided by: pm, 2026-12-17, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: only an answer needs a challenge: an `answer-pairing` that carries an answer for a request no device challenged gets `not_allowed`, and a decline of it does not. Only the member that challenged a request may answer it, or decline it once it is challenged. This amends NOC-934 point 4, whose words would refuse a decline before a challenge; the design review of #740 found the case undecided.
- Instead of: no other option was put on NOC-934.
- Topics: rfc-0019, rfc-0007, pairing
