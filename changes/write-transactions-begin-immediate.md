---
type: fix
tickets: [NOC-892]
introduced: 0.1.0
components: [core]
---
## Symptom
A write failed at once with "database is locked" while another process had the same database open and wrote to it.

## When
Two live processes opened one database on disk, for example one that syncs and one that writes, and the other committed between the write's first read and its first write.

## Cause
Write transactions began DEFERRED. One that read first could not write after another connection's commit, and SQLite answers that at once, without waiting for the busy timeout.

## Fix
Every write transaction begins IMMEDIATE: it takes the write lock before it reads, and another connection's write waits for it, up to 5 s. In a browser the database has one connection, and nothing changes there.
