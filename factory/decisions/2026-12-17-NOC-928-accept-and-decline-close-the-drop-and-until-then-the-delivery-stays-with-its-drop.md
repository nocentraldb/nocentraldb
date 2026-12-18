# 2026-12-17 · NOC-928 · `accept` and `decline` close the drop; until then the delivery stays with its drop, and closing deletes both and sends `drop-closed`

- Decided by: pm, 2026-12-17, NOC-928 (Q14 A), under the owner's condition (2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md)
- Why: the owner left RFC 0023's details to pm under one condition, that no principle breaks and an invitation never gives the app's backend or a compromised relay access to a space's content; under it pm answered A for Q12 to Q18. None of them lets the relay or the backend see an invitation or a space's content: the delivery stays sealed to the inviting account's mailbox key (Q13), and the relay only stores and forwards ciphertext (Q12, Q14, Q16). Until a drop closes, every device of the account sees its delivery. Closing deletes the drop and its delivery, and sends `drop-closed` "closed" to the other followers. A lapse sends "lapsed".
- Instead of: a delivery is deleted once one device received it (Q14 B).
- Topics: rfc-0023, invitations, relay
