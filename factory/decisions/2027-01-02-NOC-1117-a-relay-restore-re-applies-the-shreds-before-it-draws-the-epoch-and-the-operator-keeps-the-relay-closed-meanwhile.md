# 2027-01-02 · NOC-1117 · A relay restore re-applies the shreds before it draws the epoch, and the operator, not the relay, keeps the relay closed meanwhile

- Decided by: pm, following the owner's answer on NOC-1006 ("A, Keep", 2026-12-22)
- Why: the owner's NOC-1006 decision of 2026-12-22 fixed the order of a restore and who keeps the relay closed, but no file linked it to the older NOC-843 decision of 2026-12-07, whose point q says the opposite, so `pnpm decisions` showed both as current. This entry records how the two relate. It decides nothing new.
- Instead of: a `Supersedes:` line on NOC-843, which would retire its other points with point q, since a partial reversal leaves the old entry current (decision of 2026-11-08, NOC-27)
- Topics: rfc-0007, relay, restore

The NOC-1006 decision of 2026-12-22 ("A relay restore ends with `ncdb-relay end-restore` or the AWS event `end-restore`, which re-apply the shreds first and draw the epoch last") amends in part, and does not supersede, the NOC-843 decision of 2026-12-07 (thirty statements of RFC 0002 and RFC 0007 decided as written). Its point q, "step 1: the restore procedure draws a new epoch, and the relay refuses every request until it has done so", no longer holds in two parts:

- **The order.** A restore re-applies the effects of every accepted shred entry in the restored log first, and draws the new epoch last, so a new epoch means the restore has ended.
- **Who keeps the relay closed.** The operator keeps the relay closed until the restore has ended, as a step of the runbook; the relay has no code of its own that refuses requests meanwhile.

That a restore ends with a new epoch before the relay serves a request stands. Points r to y of NOC-843 stand, and so does the rest of that decision.
