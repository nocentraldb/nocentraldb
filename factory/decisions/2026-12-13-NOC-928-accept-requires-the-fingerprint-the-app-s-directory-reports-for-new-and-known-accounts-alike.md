# 2026-12-13 · NOC-928 · `accept` requires the fingerprint the app's directory reports for the invited person, for new and known accounts alike

- Decided by: Carsten, 2026-12-13, in chat with pm, on NOC-928 (A ×11), under the condition 2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md (Q7 A)
- Why: the condition requires it: without this check, a compromised relay, or a forwarded link, could deliver another account's invitation, and that account would get a member's keys. For a new account `accept` returns the NOC-472 directory notice (see NOC-926).
- Instead of: as `members.add` today, a fingerprint only for an account new to the database (Q7 B); people always compare fingerprints (Q7 C).
- Topics: rfc-0023, invitations, membership, privacy
