# 2026-12-13 · NOC-941 · A write on a read-only handle fails with `readOnly`, and a read-only open refuses a missing database and the options that write or sync

- Decided by: Carsten (2026-12-13, NOC-941, Q2 A)
- Why: a new code `readOnly` (`ErrorCode::ReadOnly`) answers every write and membership call on a read-only handle. A read-only open of a directory that holds no database fails with `notFound` and creates nothing. `read_only()` together with `in_memory()`, `relay`, `pairing`, `recover`, `agent` or `sub_agent` fails at open with `invalidValue`, so a read-only handle never syncs, and `db.sync()` reports no connection.
- Instead of: B, `notAllowed` for the writes, which reads like a role check and sends a developer to look in the wrong place; C, `invalidValue` for the writes.
- Topics: sdk-rust, api, errors, rfc-0009
