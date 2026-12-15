# 2026-12-13 · NOC-938 · A refused `removeMember` removes no one and writes no statement of its own, and a newer key it took stays

- Decided by: pm, 2026-12-13, NOC-938
- Why: an app that is refused with `accountKeyNotTaken`, `removalOverdue` or `notAllowed` retries or tells the user, and must find the account as it was: no member removed and no account key statement of the call's own. A newer key the call took before it was refused stays, as the sync would have taken it anyway.
- Instead of: "nothing is written", which a newer key the call took before its refusal would contradict; giving a taken key back on a refusal.
- Topics: rfc-0009, accounts, errors
