# 2026-12-13 · NOC-941 · A native database opens read-only with `OpenOptions::read_only()`, and later with `readOnly: true` in Node.js

- Decided by: Carsten (2026-12-13, NOC-941, Q1 A)
- Why: it is one more open option, like `in_memory()`.
- Instead of: B, `Db::open_read_only(options)`; C, `OpenOptions::reader()`, which clashes with `Role::Reader`.
- Topics: sdk-rust, api, rfc-0009
