# 2026-12-18 · NOC-953 · A stored file's row is written with whether the relay committed it, in one step

- Decided by: pm, 2026-12-18, NOC-953, in the design review of #790
- Why: A download writes the row of a file the relay holds as committed. Written in one statement with the row, nothing can fail between the two, and a failure before the rename drops the row this call wrote.
- Instead of: writing the row and then marking it committed, which leaves an uncommitted row for a file without a name when the second write fails.
- Topics: rfc-0022, files
