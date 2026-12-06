# 2026-12-06 · no ticket · A documentation PR that carries out a decision may add decision files, and pm still merges it

- Decided by: Carsten, 2026-12-06, in a comment on pm's daily note ("Das bitte umsetzen", on the recommendation that pm merges RFC text that only records the owner's decisions)
- Why: RFC pull requests that only write down the owner's decisions add a decision file in `factory/decisions/`, which put them outside the third exception; on 2026-12-05 two such PRs waited more than four hours each for the owner
- Instead of: every RFC PR that records a decision waiting for the owner's merge
- Topics: factory, merge-rule

The third exception of `.github/AI_POLICY.md` ("carrying out a decision") lets a pull request add new files to `factory/decisions/`, when each file records a decision the owner made, with its date and where it was made. It changes or removes no file there and touches nothing else in `factory/`, `.github/`, `factory/GENESIS.md` or `README.md`. pm checks each file against its source, as for every other change under this exception. A path listed in `.github/CODEOWNERS` still needs the owner's approving review.
