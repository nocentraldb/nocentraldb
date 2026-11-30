# 2026-11-30 · NOC-524 · A sidecar line quotes its statement once in its section and cites a current decision, a ticket, GENESIS words or another RFC's words

- Decided by: coding agent (NOC-524), the sidecar's format within the owner's decision 2 A
- Why: `- "<quote>" → <reference>; <reference>` under `## <RFC heading>` is one line per statement and reads in a diff. The quote must stand exactly once in its section, so it names one statement. A cited decision that a later one supersedes fails the check, since it no longer binds. Besides decision files and tickets, GENESIS words count (3 A), and so do another RFC's words, since much of an RFC follows a decided RFC that predates the decision log. The first line names the RFC; `scripts/rfc-refs.mjs --check` checks all of it, and `docs/rfc/README.md`, "The sidecar", states it.
- Instead of: a table, which breaks on quotes that hold `|`; a heading per statement; quotes checked against the whole RFC rather than their section.
- Topics: factory, design-review, rfc, gates
