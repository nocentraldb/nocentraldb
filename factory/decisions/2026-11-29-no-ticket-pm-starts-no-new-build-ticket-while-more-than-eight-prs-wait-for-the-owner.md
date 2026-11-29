# 2026-11-29 · no ticket · pm starts no new build ticket while more than eight PRs wait for the owner

- Decided by: Carsten, 2026-11-29
- Why: a PR that waits only for the owner holds no lane, so the owner's review queue grew without bound (17 open PRs, some older than two days)
- Instead of: counting only running sessions against the lane limit
- Topics: factory, pm, lanes, review

Expedite and security work may still start. While the queue is over eight, idle lanes go to the open PRs' own work: merging main, fixing CI, answering review.
