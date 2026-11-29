# 2026-11-29 · no ticket · A decision file that only records an owner decision does not reserve its PR for the owner

- Decided by: Carsten, 2026-11-29
- Why: almost every build PR adds such a file, so the rule on factory/ sent PRs to the owner that only carry out what the owner had already decided
- Instead of: treating every change under factory/decisions as owner-only
- Topics: factory, merge-rule, decisions, ai-policy

A file under factory/decisions that records a decision the owner already made, with the owner's name and date and nothing new, counts as documentation that carries out a decision (the third exception of the merge rule). pm checks it against the ticket where the owner decided. A public name counts as decided when the owner decided it on its ticket. Everything else the merge rule and AI_POLICY.md keep for the owner stays with the owner: a path in .github/CODEOWNERS, keys and cryptography, wire and on-disk formats, erasure, security fixes, gates, CI and release workflows, .github/, GENESIS.md, README.md, the rest of factory/, and any decision file that records a decision of pm or an agent.
