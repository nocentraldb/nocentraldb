# 2026-12-03 · NOC-780 · pm marks a PR ready once nothing in it is open, and PRs carry no Authorship boxes

- Decided by: owner (NOC-780, 2026-12-03, option C; and in chat the same day: remove the Authorship boxes and the duty to fill them in)
- Why: the owner got green drafts, ticked a box and then waited for CI before he could merge; ticking the box edits the PR body and re-runs the `changes` check. He is the only contributor for now, so the disclosure boxes add nothing; the rules are revisited when others contribute. pm marks a PR ready only when nothing in it is open (a question waiting in a ticket keeps it a draft), and builds stacks of 3 to 5 PRs as drafts, marked ready from the bottom up, so CI runs only on the top one. The owner reviews and merges a ready PR. pm's four exceptions stay; pm names the exception in a comment on the PR instead of ticking a box.
- Instead of: the owner ticks an Authorship box before pm marks a PR ready (the rule of 2026-10-31); A, a fast job for the body check only; B, CI skips drafts with the rules unchanged.
- Topics: factory, merge-rule, ai-policy, ci
