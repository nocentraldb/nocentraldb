# 2026-12-13 · NOC-958 · An account counts against "a space with one account" only if one of its members could sign off the erasure

- Decided by: Carsten, 2026-12-13, NOC-958 ("A")
- Why: as option A on NOC-958 states it: "an account counts against "one account" only if one of its members could sign off the erasure in that state. A reader never counts, and a writer counts only while no other account holds an admin member. Otherwise the performer's provisional sign-off stays available, with the same 7-day wait." The other account's members still see the provisional erasure during the 7 days, as members of a single-account space would. It closes the dead end where a reader of another account leaves no valid sign-off and nobody can erase anyone in the space.
- Instead of: keeping the rule, so apps remove other accounts' members before an erasure and RFC 0008 names the dead end as a known limit (B); keeping the rule and letting a reader's account sign off too, which gives readers a right they lack today (C).
- Topics: erasure, sign-off, membership, rfc-0008, rfc-0003, rfc-0009
