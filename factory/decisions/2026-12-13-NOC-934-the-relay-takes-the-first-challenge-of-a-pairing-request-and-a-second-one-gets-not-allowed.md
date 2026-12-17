# 2026-12-13 · NOC-934 · The relay takes the first challenge of a pairing request, and a second one gets `not_allowed`

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: the relay takes the first `challenge-pairing` for a request. Afterwards only that member may answer or decline it, the other followers get `pairing-closed` with reason "challenged", and a second challenge gets `not_allowed`. Every new pair of positions would give a poster's ground key another chance.
- Instead of: a new pair of positions per challenge, each of which would give a poster's ground key another chance.
- Topics: rfc-0019, rfc-0007, pairing
