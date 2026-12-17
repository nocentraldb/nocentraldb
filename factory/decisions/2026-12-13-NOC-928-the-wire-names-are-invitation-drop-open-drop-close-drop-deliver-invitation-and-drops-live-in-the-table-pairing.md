# 2026-12-13 · NOC-928 · The wire names are "invitation drop", `open-drop`, `close-drop`, `deliver-invitation`, `follow-deliveries`, `unfollow-deliveries`, `invitation-delivered` and `drop-closed`, with no new error code beyond `invalid_drop`, and drops live in the AWS table `pairing`

- Decided by: pm, 2026-12-13, NOC-928 (Q11 A), under the owner's condition (2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md)
- Why: the owner left RFC 0023's details to pm under one condition, that no principle breaks and an invitation never gives the app's backend or a compromised relay access to a space's content; under it pm answered A for all eleven questions of NOC-928, and this is that question's recommendation. Q18 A (2026-12-17) amended its "no new error code" to "no new error code beyond Q18's `invalid_drop`".
- Instead of: other names, or a table of their own (Q11 B).
- Topics: rfc-0023, rfc-0007, rfc-0019, relay, aws, invitations
