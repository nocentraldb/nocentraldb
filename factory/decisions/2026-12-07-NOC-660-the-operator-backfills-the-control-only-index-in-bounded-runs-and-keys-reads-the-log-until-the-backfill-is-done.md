# 2026-12-07 · NOC-660 · The operator backfills the control-only index in bounded runs, and keys reads the log until the backfill is done

- Decided by: pm (2026-12-07, NOC-660)
- Why: a `log` table written before the index holds control items without `control_position`, which the index cannot hold. The operator invokes the relay's function with `{"ncdb-relay":"index-controls"}` until a run reports `completed` or `done`; each run scans `log` for such items, gives them the attribute until its time is spent, and stores where it stopped in the reserved item `index` of `spaces`, as the orphan sweep stores its cursor. One switch for the whole table, `done` in that item, turns the index on for `keys`; until then `keys` reads the log with its filter, so a backfill stopped halfway changes nothing a member sees. A run does nothing while the index is missing or DynamoDB is still building it. Tables made with the index start done.
- Instead of: a switch per space on each space's head item, which writes more items and adds code for no gain; a migration that runs on its own at deploy, which would write to the production tables without the operator.
- Topics: relay, aws, deploy, rfc-0007
