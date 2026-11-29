# 2026-11-29 · NOC-676 · An ad-hoc copy points a reference among the copied objects at the copy, and clears and counts a reference to an object not copied

- Decided by: Carsten (2026-11-29, NOC-676, C)
- Why: It keeps a sub-agent to what it was given: no id of a space or object it was not given reaches the ad-hoc space, and a reference to an object not copied behaves as it did before, as a link does.
- Instead of: Keeping a reference to an object not copied naming the source (NOC-619 A), which would show the sub-agent the source space's id and the target's id.
- Topics: ad-hoc-spaces, references, rfc-0009, rfc-0018
- Supersedes: 2026-11-29-NOC-668-an-ad-hoc-copy-points-a-reference-among-the-copies-at-the-copy-and-keeps-one-to-an-object-not-copied.md

NOC-619 A was decided on the premise that an ad-hoc copy kept every reference naming the source; in fact it cleared each one that is not an edge end and counted it in `clearedLinks` / `cleared_links`. A reference among the objects copied in one call now names the copy, as a move writes references among the objects it moves (RFC 0018, R4). The ends of a copied edge keep their own rule (NOC-649 Q1 A).
