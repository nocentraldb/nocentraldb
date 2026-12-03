# 2026-12-01 · NOC-717 · The decision log takes only contract changes, and a session reads it by topic, RFC and the factory's decisions

- Decided by: Carsten, 2026-12-01, Option 1 on NOC-717 (https://linear.app/nocentraldb/issue/NOC-717/owner-decision-log-only-for-contract#comment-56de6464)
- Why: the log had grown to 766 files, many of them implementation details, and every session read its whole index at start, about 87 KB or 20,000 tokens. A log of contract changes, read by what a ticket touches, costs less and keeps what binds later work.
- Instead of: targeted reading alone, with the log still taking every decision (Option 2); or keeping both as they were (Option 3)
- Topics: factory, log
- What changes: the log takes decisions that change a contract: an RFC, a public API, a format, the factory. A choice inside the core goes into the PR and the commit. At start a session reads `pnpm decisions --topic <tag>` and `--rfc NNNN` for what its ticket touches, `--ticket` for its ticket, and `pnpm decisions --topic factory`, not the whole index. Existing implementation-level entries stay and carry the topic `impl`, which `pnpm decisions`, `--index` and `--since` leave out and `--all`, `--ticket`, `--topic` and `--rfc` include.
