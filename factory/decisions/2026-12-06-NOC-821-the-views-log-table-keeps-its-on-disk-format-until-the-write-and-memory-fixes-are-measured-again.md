# 2026-12-06 · NOC-821 · The view's log table keeps its on-disk format until the write and memory fixes are measured again

- Decided by: Carsten, 2026-12-06, on NOC-821
- Why: NOC-691 measured about 320 bytes per change in memory after open, but writes slowing down with the log (NOC-819) limit a long-lived space well before its memory does; fixing that and NOC-820 first gives the numbers to decide on with.
- Instead of: indexed columns in the log table now, an on-disk format change with a migration; or never, accepting about 320 bytes per change in memory
- Topics: local-view, log, memory, format

The `log` table keeps its format. NOC-819 and NOC-820 are fixed without a format change, NOC-691's tools measure again, and the question of indexed columns comes back to the owner with those numbers (NOC-824).
