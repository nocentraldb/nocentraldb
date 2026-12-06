# 2026-12-05 · NOC-771 · The space-key backup seals its keys with a hybrid construction from the start

- Decided by: Carsten, 2026-12-05, on NOC-771 (comment c9d37bc4, "Option 1"), at a consumer's request
- Why: the threat is harvest-now-decrypt-later; the space-key backup (NOC-498, NOC-501) sits at the relay and in its backups for years and has no format yet, so it can take hybrid wrapping without a migration. The construction is the owner's to name in RFC 0010's change (NOC-501).
- Instead of: hybrid wrapping everywhere in its own RFC, changing RFC 0003 for every long-stored wrapped key with a migration; recording it as a known limitation and revisiting before 1.0.
- Topics: rfc-0010, crypto, recovery, security
