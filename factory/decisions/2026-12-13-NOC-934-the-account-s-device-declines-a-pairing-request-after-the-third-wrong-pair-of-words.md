# 2026-12-13 · NOC-934 · The account's device declines a pairing request after the third wrong pair of words

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: after the third wrong word pair, the challenging device's SDK declines the request, and the new device's `completed` rejects with `pairingDeclined`.
- Instead of: no other option was put on NOC-934.
- Topics: rfc-0019, pairing
