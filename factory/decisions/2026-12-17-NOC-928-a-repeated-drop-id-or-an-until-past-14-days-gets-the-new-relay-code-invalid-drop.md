# 2026-12-17 · NOC-928 · A repeated drop id or an `until` past 14 days gets the new relay code `invalid_drop`, which the SDK reports as `invalidValue`

- Decided by: pm, 2026-12-17, NOC-928 (Q18 A), under the owner's condition (2026-12-13-NOC-928-an-invitation-never-gives-the-apps-backend-or-the-relay-access-to-a-spaces-content.md)
- Why: the client draws a new id, or a shorter `until`, and retries, and `malformed` keeps meaning a bug. It amends Q11 A's "no new error code" to "no new error code beyond Q18's `invalid_drop`", and Q15 A's two `malformed` cases become `invalid_drop`.
- Instead of: widening `malformed` to cover them, which changes RFC 0007's definition ("not well-formed or not canonical CBOR", reported as a bug, never retried) and RFC 0019's use of it (Q18 B); `rate_limited` for the `until`, as a limit, and `invalid_drop` for the id (Q18 C).
- Topics: rfc-0023, rfc-0007, relay, errors, invitations
