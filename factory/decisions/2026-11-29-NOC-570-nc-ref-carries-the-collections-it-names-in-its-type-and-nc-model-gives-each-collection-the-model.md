# 2026-11-29 · NOC-570 · nc.ref carries the collections it names in its type, and nc.model gives each collection the model

- Decided by: coding agent (NOC-570)
- Why: A query through a reference types a through field by its target's field and each item's `$targets` as a read of the target, as RFC 0018 asks TypeScript to check `.where(...)`; the type of a collection alone does not know the other collections.
- Instead of: Typing a through field's value and `$targets` as `unknown`, which leaves the check RFC 0018 asks for to run time.
- Topics: rfc-0018, sdk-ts, types, indexes, rfc-0005
