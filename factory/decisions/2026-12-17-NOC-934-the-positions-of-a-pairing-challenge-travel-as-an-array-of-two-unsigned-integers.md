# 2026-12-17 · NOC-934 · The positions of a pairing challenge travel as an array of two unsigned integers

- Decided by: pm, 2026-12-17, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: `challenge-pairing`, `pairing-challenge` and `pairing-posted` carry the two positions as an array of two unsigned integers, different, from 1 to 32, in increasing order (NOC-934 point 4); the design review of #740 found the encoding undecided.
- Instead of: no other option was put on NOC-934.
- Topics: rfc-0019, rfc-0007, pairing
