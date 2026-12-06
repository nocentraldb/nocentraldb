# 2026-12-06 · NOC-815 · Every change that creates, updates, deletes or restores an object, or holds an operation on one of its fields, moves its version on

- Decided by: Carsten, 2026-12-06, NOC-815 Q4 A
- Why: any change that touches the object counts, so a summary of a deleted or restored note reads as no longer current.
- Instead of: counting only changes to declared fields, which leaves out a delete or a restore.
- Topics: rfc-0009, sdk-api
