# 2026-12-17 · NOC-934 · The account's device keeps the invitation it holds when it challenges a pairing request, and ignores other bytes under that id

- Decided by: pm, 2026-12-17, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: when the account's device draws the positions, it keeps the invitation it holds for that request id. A later request with the same id and other sealed bytes is ignored. `accept` checks the answer against the invitation kept at the challenge. A replay of a request carries the same sealed bytes.
- Instead of: no other option was put on NOC-934.
- Topics: rfc-0019, rfc-0007, pairing
