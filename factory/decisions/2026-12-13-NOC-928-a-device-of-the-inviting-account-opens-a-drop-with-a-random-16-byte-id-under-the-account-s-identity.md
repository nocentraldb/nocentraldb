# 2026-12-13 · NOC-928 · A device of the inviting account opens a drop with a random 16-byte id under the account's identity, and the app sends identity and id in its link

- Decided by: Carsten, 2026-12-13, in chat with pm, on NOC-928 (A ×11), under the condition 2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md (Q3 A)
- Why: the owner said the details of RFC 0023 matter less than one condition, that no principle breaks and an invitation never gives the app's backend or a compromised relay access to a space's content; under it the answer to NOC-928 was A for all eleven questions, and this is that question's recommendation.
- Instead of: the app's backend mints the id, and the relay takes any id for an identity it serves (Q3 B); no id, so anyone who knows the identity delivers (Q3 C).
- Topics: rfc-0023, invitations, relay
