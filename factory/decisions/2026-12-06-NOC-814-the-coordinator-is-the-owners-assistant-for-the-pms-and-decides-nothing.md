# 2026-12-06 · NOC-814 · The coordinator is the owner's assistant for the pms and decides nothing

- Decided by: Carsten, 2026-12-06, directly to the coordinator
- Why: The coordinator's role must survive restarts and compaction, and pms need to know what it does and does not do.
- Instead of: a coordinator whose role lives only in its session, and that re-checks owner decisions a pm reports
- Topics: factory, coordinator, merging

The coordinator keeps the owner's queue of what the pms bring to the owner, ranked and timed to the owner's working windows. It does not validate owner decisions a pm reports: what a pm says the owner decided counts, wherever the owner said it. It prescribes nothing to a pm. Its role is written in `factory/roles/coordinator.md`.
