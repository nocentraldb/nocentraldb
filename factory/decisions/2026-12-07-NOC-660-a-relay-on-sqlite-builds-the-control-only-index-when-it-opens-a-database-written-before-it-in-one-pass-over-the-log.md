# 2026-12-07 · NOC-660 · A relay on SQLite builds the control-only index when it opens a database written before it, in one pass over the log

- Decided by: pm (2026-12-07, NOC-660)
- Why: the relay creates its schema with `CREATE ... IF NOT EXISTS` each time it opens a database, so the partial index `log_controls` is one more such statement. SQLite builds it in one pass over the log, at the first open after the upgrade, before the relay serves anything; a self-hosted relay pays it once, in time on its disk. Every read through the index then sees every control row, with no switch and no state for a half-done migration.
- Instead of: a separate migration command the operator runs, which leaves `keys` without the index until someone runs it and needs a switch like DynamoDB's; building the index lazily or in bounded steps while the relay serves, which needs the same switch for no gain on a local disk.
- Topics: relay, rfc-0007
