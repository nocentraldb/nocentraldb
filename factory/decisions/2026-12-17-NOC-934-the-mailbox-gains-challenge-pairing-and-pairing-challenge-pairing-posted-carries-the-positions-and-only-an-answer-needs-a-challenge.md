# 2026-12-17 · NOC-934 · The mailbox gains `challenge-pairing` and `pairing-challenge`, `pairing-posted` carries the positions, and only an answer needs a challenge

- Decided by: pm, 2026-12-17, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: a new `challenge-pairing`, member → relay: {2 req, 3 request id, 4 positions}; a new `pairing-challenge`, relay → new device: {3 request id, 4 positions}; `pairing-posted` gains key 5, positions, so `pairing-status` after a reconnect returns them. Positions are two different integers from 1 to 32, increasing; anything else is `malformed`. An `answer-pairing` that carries an answer for a request not yet challenged gets `not_allowed`; a decline of a request not yet challenged does not. Only the member that challenged a request may answer it, or decline it once it is challenged.
- Instead of: refusing a decline before a challenge, as point 4's words of 2026-12-13 read.
- Topics: rfc-0019, rfc-0007, pairing
- Supersedes: 2026-12-13-NOC-934-the-mailbox-gains-challenge-pairing-and-pairing-challenge-and-pairing-posted-carries-the-positions.md
