# 2026-12-13 · NOC-934 · The account's device declines a pairing request after the third wrong pair of words

- Decided by: Carsten, 2026-12-13, NOC-934 (R ×16, under 2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: after the third wrong word pair, the challenging device's SDK declines the request, and the new device's `completed` rejects with `pairingDeclined`. Without a limit, retries add chances as new positions would.
- Instead of: no limit, which leaves a wrong word able to be retried without end.
- Topics: rfc-0019, pairing
