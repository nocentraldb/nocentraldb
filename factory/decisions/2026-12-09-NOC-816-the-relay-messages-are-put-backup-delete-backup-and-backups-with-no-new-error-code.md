# 2026-12-09 · NOC-816 · The relay's backup messages are `put-backup`, `delete-backup` and `backups`, and a refusal uses `bad_record` or `not_allowed`, no new error code

- Decided by: Carsten, 2026-12-09, NOC-816 Q4 names ("Dann stimme ich allen Empfehlungen zu.")
- Why: as recommended on NOC-816: `put-backup {req, backup}`, `delete-backup {req, space}`, `backups {req, certificate, after}` answered by `backups {req, backups, next}`. A bad backup gets `bad_record`, as a bad person-key record does; a `backups` request with a bad certificate gets `not_allowed`.
- Instead of: a new error code for backups, one more code for clients to handle with nothing the existing two do not say.
- Topics: rfc-0007, relay, format, public-api
