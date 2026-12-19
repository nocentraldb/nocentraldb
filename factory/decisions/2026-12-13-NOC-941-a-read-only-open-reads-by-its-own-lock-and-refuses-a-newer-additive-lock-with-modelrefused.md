# 2026-12-13 · NOC-941 · A read-only open reads by its own lock, and refuses a newer additive lock with `modelRefused`

- Decided by: Carsten (2026-12-13, NOC-941, Q3 A)
- Why: the same lock, or an older lock the stored one descends from, opens and reads by its own lock, as an old client does today. A newer additive lock is refused with `modelRefused`, whose message says the writer must open with that lock first, because a read-only open cannot migrate the view. Another `model.id`, or a lock that is not additive, is `modelRefused`, as today. If the writer moves the store to a newer lock while the reader is open, the reader keeps reading by its own lock, as an old client does.
- Instead of: B, opening a newer lock and reading by the stored lock, with its new fields unset, which is silent: a developer cannot tell missing data from an old store; C, refusing every lock that is not exactly the stored one, which is safe but makes every app update reach both processes at once.
- Topics: sdk-rust, schema, model-lock, rfc-0009
