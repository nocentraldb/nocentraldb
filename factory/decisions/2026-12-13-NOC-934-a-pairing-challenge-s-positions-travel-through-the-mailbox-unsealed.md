# 2026-12-13 · NOC-934 · A pairing challenge's positions travel through the mailbox unsealed

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: a poster fixed its keys before the positions were drawn, and the account's device compares against its own positions, so a relay that alters them only makes `accept` fail. The relay learns two numbers.
- Instead of: sealing the positions, which would add an HPKE label to RFC 0003.
- Topics: rfc-0019, rfc-0007, pairing
