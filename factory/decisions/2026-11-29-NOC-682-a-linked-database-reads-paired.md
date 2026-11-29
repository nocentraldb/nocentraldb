# 2026-11-29 · NOC-682 · A linked database reads `origin` as `paired`, and its pairing rewrites the note

- Decided by: Carsten, 2026-11-29, on NOC-682 (Q2, A)
- Why: linking is pairing a database that already has data (RFC 0010 Q10), and `origin` says how the database came to the account it is in now, which another device created; an app must not seed again for the person's account. The data the database wrote under its own account stays.
- Instead of: keeping `created` (B), which would name an account the database no longer holds.
- Topics: rfc-0010, accounts, linking, pairing
