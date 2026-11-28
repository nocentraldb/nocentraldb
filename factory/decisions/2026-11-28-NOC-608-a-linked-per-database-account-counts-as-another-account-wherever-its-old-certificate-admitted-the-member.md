# 2026-11-28 · NOC-608 · A linked per-database account counts as another account wherever its old certificate admitted the member

- Decided by: Carsten (2026-11-28, NOC-608, point 5, A)
- Why: the fold reads only the control state and headers, and no link statement in v1 (NOC-307); the old certificate names the old account key and no statement of the recovery key, so the comparison can fail to recognise one account but never joins two.
- Instead of: treating it as the same account through the link statement.
- Topics: rich-text, rfc-0013, rfc-0010, accounts
