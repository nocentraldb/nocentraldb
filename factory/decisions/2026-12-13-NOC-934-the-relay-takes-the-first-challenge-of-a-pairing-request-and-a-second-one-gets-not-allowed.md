# 2026-12-13 · NOC-934 · The relay takes the first challenge of a pairing request, and a second one gets `not_allowed`

- Decided by: Carsten, 2026-12-13, NOC-934 (R ×16, under 2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: the relay takes the first `challenge-pairing` for a request. Afterwards only that member may answer or decline it, the other followers get `pairing-closed` with reason "challenged", and a second challenge gets `not_allowed`. Every new pair of positions would give a poster's ground key another chance.
- Instead of: new positions for each challenge, which gives a poster's ground key another chance each time.
- Topics: rfc-0019, pairing
