# 2026-11-28 · NOC-618, NOC-616 · A rich-text field's state records the stamp order of the latest operation parked on it

- Decided by: Carsten, 2026-11-28, on NOC-618, through pm
- Why: the view folds a field again in stamp order when an operation arrives earlier than one it has folded or parked; a parked operation leaves nothing else in the field's state, so the state keeps the stamp order of the latest one to park, deterministic and kept across a reopen, at one comparison per fold.
- Instead of: an index in the log of the parked rich-text operations per field, rebuilt on reopen by opening every folded change's payload; or folding the field again on every arrival while it has any parked operation, which needs one of the two to know that it has.
- What this changes: the state's canonical CBOR map takes key 5, `[[change, position], author, stamp]` of the latest operation parked on the field, written only once one has parked; a state without it reads as before.
- Topics: rich-text, rfc-0013, on-disk-format, convergence
