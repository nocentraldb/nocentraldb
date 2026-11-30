# 2026-11-30 · NOC-524 · Each RFC has a sidecar, NNNN.refs.md, that names what decided each of its statements, and the gate checks its form

- Decided by: Carsten, 2026-11-30, on NOC-524 (2 A)
- Why: the RFC's prose names no decision by its id (NOC-454), so the references stand beside it: one line per decided statement, with its section, a short quote, and a decision file or a ticket. A gate check confirms that each cited decision file exists and that each quote still stands in the RFC (`scripts/rfc-refs.mjs`), so a later edit of the RFC cannot leave its sidecar stale.
- Instead of: references inline in the RFC (B), which reverses NOC-454; references only in the PR description (C), lost after the merge.
- Topics: factory, design-review, rfc, gates
