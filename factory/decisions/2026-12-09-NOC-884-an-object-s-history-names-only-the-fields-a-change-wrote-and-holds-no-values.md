# 2026-12-09 · NOC-884 · An object's history names only the fields a change wrote, and holds no values

- Decided by: Carsten, 2026-12-09, NOC-884 (option C)
- Why: names alone give nexus-flow signed authors and a readable history now (R6 needs only the signer), erasure reaches nothing new, and rich text needs no answer. Values in a second index are a privacy question of their own, which GENESIS's erasure promise has to cover first. They may come later, in an RFC of their own, once nexus-flow shows it needs them; the index can then grow values additively.
- Instead of: the values of basic fields in each entry (option B), now.
- Topics: rfc-0009, sdk-api, local-view
