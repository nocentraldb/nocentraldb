# 2026-12-22 · NOC-1006 · A relay restore ends with `ncdb-relay end-restore` or the AWS event `end-restore`, which re-apply the shreds first and draw the epoch last

- Decided by: Carsten, 2026-12-22, NOC-1006 ("A, Keep")
- Why: the answer "A" to NOC-1006's first question: self-hosted, `ncdb-relay end-restore --database <path>`, run while the server is stopped; on AWS, the operator event `{"ncdb-relay":"end-restore"}` on the existing relay function, in several passes through the field `after`; it re-applies the accepted shreds first and draws the new epoch last; until then the relay stays closed, as a runbook step, with no code of its own.
- Instead of: B, drawing the epoch first and then re-applying the shreds, in RFC 0007's order.
- Topics: relay, rfc-0007, aws
