# 2026-12-13 · NOC-934 · The new device's `challenged` rejects as `completed` does when the request closes without a challenge

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: if the request closes without a challenge, `challenged` rejects the same way `completed` does.
- Instead of: no other option was put to the owner on NOC-934.
- Topics: rfc-0019, pairing
