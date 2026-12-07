# 2026-12-06 · NOC-815 · An id the copy holds no change of adds nothing to a version, and objects with no change give the empty version

- Decided by: Carsten, 2026-12-06, NOC-815 Q4 B
- Why: an id another member created that this copy has not received yet is a normal case; the empty version comes before every other version, so an agent answers instead of failing.
- Instead of: refusing an unknown id with `notFound`.
- Topics: rfc-0009, sdk-api
