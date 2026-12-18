# 2026-12-13 · NOC-928 · A delivered invitation is sealed with HPKE to the inviting account's RFC 0019 mailbox key, bound to the drop and padded to 317 bytes

- Decided by: pm, 2026-12-13, NOC-928 (Q4 A), under the owner's condition (2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md)
- Why: the condition requires it: the relay and the app's backend only pass along ciphertext. The mailbox record is checked against the identity first, and `info` = "nocentraldb/invitation-delivery" || recovery key || statement number || drop id.
- Instead of: a key drawn per drop, kept in the account space (Q4 B); no seal, since an invitation is public (Q4 C).
- Topics: rfc-0023, rfc-0003, invitations, crypto, privacy
