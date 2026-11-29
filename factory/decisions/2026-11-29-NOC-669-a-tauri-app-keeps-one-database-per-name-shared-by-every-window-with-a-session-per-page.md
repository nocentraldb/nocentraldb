# 2026-11-29 · NOC-669 · A Tauri app keeps one database per name, shared by every window with a session per page, and closes it with its last session

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q8 A)
- Why: the app's process can do what the browser cannot: hold one database for every window, so two cores never write one SQLite file and one keystore entry. A session with another lock is refused with `modelRefused`, and one with another relay under the error the browser gives a tab with another relay, so two relays never take turns on one database. The database closes when its last session ends, and opens again in milliseconds.
- Instead of: one core per window (B); keeping the database open until the app exits (C).
- Topics: tauri, rfc-0020, sessions, storage
