# 2026-12-13 · NOC-958 · An account counts against "a space with one account" only if one of its members could sign off the erasure

- Decided by: Carsten, 2026-12-13, NOC-958 ("A")
- Why: a reader of another account, such as an app's helper, left no valid sign-off, so nobody could erase anyone in the space; option A closes that dead end without giving anyone a new right.
- Instead of: keeping the rule, so apps remove other accounts' members before an erasure and RFC 0008 names the dead end as a known limit (B); keeping the rule and letting a reader's account sign off too, which gives readers a right they lack today (C).
- Topics: erasure, sign-off, membership, rfc-0008, rfc-0003, rfc-0009
