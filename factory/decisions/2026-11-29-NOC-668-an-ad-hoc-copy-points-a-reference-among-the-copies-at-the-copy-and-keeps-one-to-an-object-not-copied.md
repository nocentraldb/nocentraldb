# 2026-11-29 · NOC-668 · An ad-hoc copy points a reference among the copied objects at the copy, and keeps a reference to an object not copied

- Decided by: Carsten (2026-11-29, NOC-619, A)
- Why: It matches what a move does since RFC 0018 R4, and gives a sub-agent a self-contained copy without the app mapping ids; a reference to an object not copied stays a cross-space reference as RFC 0004 reads it.
- Instead of: Keeping every reference naming the source (B), or clearing and counting a reference to an object not copied, as a link is (C).
- Topics: ad-hoc-spaces, references, rfc-0009, rfc-0018

A reference to an object not copied is no longer cleared and no longer counted in `clearedLinks` / `cleared_links`; the sub-agent reads its value, the source space's id and the target's id, and resolves it as `notAccessible` unless it holds that space. The ends of a copied edge follow the same rule (NOC-649 Q1 A).
