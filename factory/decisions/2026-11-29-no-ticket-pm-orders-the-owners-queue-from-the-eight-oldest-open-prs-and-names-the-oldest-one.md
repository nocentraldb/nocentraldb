# 2026-11-29 · no ticket · pm orders the owner's queue from the eight oldest open PRs and names the oldest one

- Decided by: Carsten, 2026-11-29
- Why: ordering by urgency alone let new work push old PRs down every time, and some waited more than two days
- Instead of: a top-three list by urgency, with everything else counted only in a total
- Topics: factory, pm, review, priorities

When pm is asked what waits for the owner, it takes the eight oldest open items that need the owner, orders them by the current goal, and always names the oldest one and the total. These items are open questions on tickets and PRs that need the owner's approval. A PR that pm may merge itself is not listed. Work that became a PR was already prioritised, so it is merged soon. The order within a few PRs may differ from their age.
