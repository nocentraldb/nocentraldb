# 2026-11-29 · NOC-673 · A Tauri page that names another relay than the open database is refused with invalidValue

- Decided by: Carsten, 2026-11-29, on NOC-673 (Q1 A)
- Why: RFC 0020 refuses a session whose relay differs from the open database's "as a browser tab is", but the browser's error name was not decided yet (RFC 0012). `invalidValue` needs no new public code, follows the version refusal of NOC-669 (Q4), and its message names the database and says that every page that opens it names the same relay. Two relays never take turns on one database. A relay URL, a relay function and no relay are three different relays.
- Instead of: a new error code such as `relayMismatch`, which browser tabs would take later too (B).
- Topics: tauri, rfc-0020, errors, sessions, relay
