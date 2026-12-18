# 2026-12-17 · NOC-931 · A read-only open refuses a browser database with `invalidValue`, and a refused macOS build fails with `keyStoreAccessDenied`

- Decided by: pm, 2026-12-17, NOC-931
- Why: `read_only()` together with `browser(name)` fails with `invalidValue`, as the other options that a read-only open refuses do: a browser database is held by one worker at a time (RFC 0009, "One tab at a time in a browser"), so there is no writer beside which another process could read. A read-only open that the macOS key store refuses fails with `keyStoreAccessDenied`, as `Db::open` does (NOC-988); a missing entry stays `storageFailed`.
- Instead of: leaving both cases unstated in RFC 0009, after NOC-941 was decided before `OpenOptions::browser` and `keyStoreAccessDenied` reached main.
- Topics: sdk-rust, api, errors, rfc-0009
