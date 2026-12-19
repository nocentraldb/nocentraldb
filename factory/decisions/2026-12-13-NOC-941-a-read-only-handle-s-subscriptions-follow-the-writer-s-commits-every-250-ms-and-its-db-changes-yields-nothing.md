# 2026-12-13 · NOC-941 · A read-only handle's subscriptions follow the writer's commits every 250 ms, and its `db.changes()` yields nothing

- Decided by: Carsten (2026-12-13, NOC-941, Q4 A)
- Why: every read sees the last state the writer committed. `subscribe` on a read-only handle follows the writer's commits: the SDK checks SQLite's commit counter every 250 ms and re-runs the subscribed queries when it moved, so a change reaches a subscriber within about 250 ms plus the query. `db.changes()` on a read-only handle yields nothing, and the RFC says so: a reader sees commits, not folds, so it cannot tell which objects a fold touched.
- Instead of: B, the same with an interval the app names; C, refusing subscriptions on a read-only handle with `readOnly`, so the app reads again on its own timer.
- Topics: sdk-rust, api, subscriptions, rfc-0009
