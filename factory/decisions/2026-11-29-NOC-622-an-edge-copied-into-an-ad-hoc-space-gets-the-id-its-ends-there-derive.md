# 2026-11-29 · NOC-622 · An edge copied into an ad-hoc space gets the id its ends there derive: the copies when both ends were copied, the sources otherwise

- Decided by: Carsten (2026-11-29, NOC-622, Q1 A, Q2 A, Q3, Q4 A)
- Why: A random id would let a later create of the same pair in the ad-hoc space make a second edge, which is the move's problem again for copies.
- Instead of: Keeping a random id and saying so in RFC 0018.
- Topics: rfc-0018, rfc-0009, edges, ad-hoc-spaces, ids

This decides edge ends only; NOC-619, the rule for other references among copied objects, stays open. Which ends an edge with only one end copied names is open with the owner; until then it is copied as before, with a fresh id and its ends cleared. Two edges whose copies would be one are refused with invalidValue (NOC-623).
