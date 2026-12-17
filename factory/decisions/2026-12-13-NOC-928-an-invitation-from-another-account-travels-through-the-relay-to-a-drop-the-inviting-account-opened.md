# 2026-12-13 · NOC-928 · An invitation from another account travels through the relay, to a drop the inviting account opened

- Decided by: Carsten, 2026-12-13, in chat with pm, on NOC-928 (A ×11), under the condition 2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md (Q1 A)
- Why: carried through the relay, the invitation lets the relay learn who is about to join. That is metadata, not content, so it does not break the owner's condition that an invitation never gives the app's backend or a compromised relay access to a space's content. It reverses NOC-64, which did not take a mailbox at the relay that carries invitations because the relay then learns who is about to join.
- Instead of: through the app's backend only, as RFC 0015 describes, with no NoCentralDB change (Q1 B); through the account's RFC 0019 pairing mailbox, by identity, with no drop (Q1 C).
- Topics: rfc-0023, rfc-0009, rfc-0019, invitations, relay, membership
- Supersedes: 2026-11-09-NOC-64-an-invitation-is-the-joining-member-s-public-identity-which.md
