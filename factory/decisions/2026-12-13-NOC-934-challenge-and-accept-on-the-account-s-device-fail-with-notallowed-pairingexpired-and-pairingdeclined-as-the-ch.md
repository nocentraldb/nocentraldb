# 2026-12-13 · NOC-934 · `challenge()` and `accept` on the account's device fail with `notAllowed`, `pairingExpired` and `pairingDeclined` as the challenge requires

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: `challenge()` fails with `notAllowed` when the request already has positions, either another device's or this device's from an earlier call, and with `pairingExpired` when the request is no longer open. `accept` fails with `notAllowed` before `challenge()` has resolved. The third pair of words that does not match fails `accept` with `pairingDeclined`.
- Instead of: no other option was put to the owner on NOC-934.
- Topics: rfc-0019, pairing
