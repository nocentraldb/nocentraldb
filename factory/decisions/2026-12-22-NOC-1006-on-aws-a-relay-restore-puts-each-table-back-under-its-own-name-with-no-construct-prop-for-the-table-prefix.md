# 2026-12-22 · NOC-1006 · On AWS, a relay restore puts each table back under its own name, with no construct prop for the table prefix

- Decided by: Carsten, 2026-12-22, NOC-1006 ("A, Keep")
- Why: the answer "Keep" to NOC-1006's second question: restore in place, in the runbook, with no code change; each table is restored to a copy, the original is deleted, and the copy is restored back under the original name; point-in-time recovery and TTL are switched on again, then the stage opens; the deleted original stays restorable for 35 days.
- Instead of: Prefix, a new construct prop such as `tablePrefix`, so the stack points at the restored tables and nothing is deleted.
- Topics: relay, aws, rfc-0007
