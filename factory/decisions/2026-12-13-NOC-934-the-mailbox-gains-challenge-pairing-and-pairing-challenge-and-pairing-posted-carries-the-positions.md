# 2026-12-13 · NOC-934 · The mailbox gains `challenge-pairing` and `pairing-challenge`, and `pairing-posted` carries the positions

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: a new `challenge-pairing`, member → relay: {2 req, 3 request id, 4 positions}; a new `pairing-challenge`, relay → new device: {3 request id, 4 positions}; `pairing-posted` gains key 5, positions, so `pairing-status` after a reconnect returns them. Positions are two different integers from 1 to 32, increasing; anything else is `malformed`. An `answer-pairing` for a request not yet challenged gets `not_allowed`.
- Instead of: no other option was put on NOC-934.
- Topics: rfc-0019, rfc-0007, pairing
