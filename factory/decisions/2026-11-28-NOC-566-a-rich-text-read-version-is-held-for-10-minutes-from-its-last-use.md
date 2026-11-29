# 2026-11-28 · NOC-566 · A rich-text read version is held for 10 minutes from its last use, its read or an edit made with it

- Decided by: Carsten (2026-11-27, NOC-566, A)
- Why: an agent turn with tool calls takes seconds to a few minutes, and counting from the last use keeps a chain of edits in one turn from expiring halfway; an expired version costs one read and a `versionExpired` that says so. The limit is the SDKs' default, not a format: the database holds its versions in memory, never across an open, so it can change without a migration.
- Instead of: 1 hour (B), which holds memory per open read for agents that moved on long ago; or no time limit with a cap per field (C), which ties correctness to how long a device runs.
- Topics: rich-text, rfc-0013, agents
