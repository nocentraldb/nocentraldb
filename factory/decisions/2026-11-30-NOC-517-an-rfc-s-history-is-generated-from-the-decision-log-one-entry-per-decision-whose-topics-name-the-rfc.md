# 2026-11-30 · NOC-517 · An RFC's History is generated from the decision log, one entry per decision whose topics name the RFC, and the RFC keeps no hand-written History

- Decided by: Carsten, 2026-11-30, on NOC-517 (option 1)
- Why: four open pull requests added a line at the end of RFC 0009's History at once, and each merge made the next one conflict; with the merge queue a conflicting pull request needs a push, which dismisses the owner's approval. The decision log already records what changed and why, one file per decision, so it never conflicts. `pnpm decisions --rfc NNNN` prints the History: each decision whose topics name `rfc-NNNN`, by date, with its ticket, title and file, a superseded one marked. The RFC's own "History" section holds one line that points to it. A wording fix that decides nothing gets no entry.
- Instead of: pm adding the line on main after the merge (2), which writes to main outside a pull request; one file per History entry rendered by the docs build (3), so an RFC no longer reads as one file; keeping the list and resolving the conflicts (4).
- Topics: rfc, decision-log, factory, merge-conflicts
