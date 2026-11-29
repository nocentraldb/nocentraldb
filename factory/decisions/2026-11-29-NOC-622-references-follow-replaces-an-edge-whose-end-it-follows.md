# 2026-11-29 · NOC-622 · references.follow replaces an edge whose end it follows: it deletes the edge and creates the edge of the new ends, its fields copied, in one write

- Decided by: Carsten (2026-11-29, NOC-622, Q1 A, Q2 A, Q3, Q4 A)
- Why: An end never changes, so updating it would break the edge's id; replacing the edge keeps one edge per pair and is what the app would otherwise do by hand.
- Instead of: Listing edge ends but refusing them with notAllowed, or leaving edge ends out of throughTraces.
- Topics: rfc-0018, edges, references, sdk-api

The write's `ids` give each new edge's id in the order of the list, and the old id is its entry's `id`: no new field on `Written` (pm, 2026-11-29, NOC-623).
