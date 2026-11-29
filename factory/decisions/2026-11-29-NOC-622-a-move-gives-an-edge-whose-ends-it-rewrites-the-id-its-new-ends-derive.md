# 2026-11-29 · NOC-622 · A move gives an edge whose ends it rewrites the id its new ends derive

- Decided by: Carsten (2026-11-29, NOC-622, Q1 A, Q2 A, Q3, Q4 A)
- Why: The move writes ends among the moved objects with the new space, so keeping the old id would leave one pair with two edges once the pair is created there; the derived id keeps "the id follows from its ends" true for every honest writer.
- Instead of: Keeping the id and finding the edge through the end index at each create (no longer one lookup, and two offline devices still make two edges), or leaving it and saying so.
- Topics: rfc-0018, rfc-0016, edges, moves, ids

The trace in the old space keeps the old id, and the move's `ids` give the id in the new space. An edge whose ends the move leaves as written keeps its id.
