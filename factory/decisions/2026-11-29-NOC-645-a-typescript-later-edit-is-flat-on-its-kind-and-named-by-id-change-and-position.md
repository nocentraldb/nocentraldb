# 2026-11-29 · NOC-645 · A TypeScript later edit is flat on its `kind` and named by `id`, `change` and `position`, and `carryOver` answers what `write` answers

- Decided by: Carsten, 2026-11-29
- Why: `space.moves.laterEdits()` gives `[{ id, space, edits }]`, and each edit is `{ id, change, position, kind, … }`: `"set"` with `field` and `value` (`null` for a clear), `"add"` or `"remove"` with `field` and `elements`, and `"delete"`, `"restore"` or `"other"` with nothing more. `id` matches the entry's `id`; there is no `collection`, since `carryOver` names an edit only by its object, change and position, as the Rust SDK's `carry_over` does. Values read as a read gives them. `carryOver(edits)` answers `{ change, ids }`.
- Instead of: mirroring the Rust SDK's `{ object, collection, change, position, edit: { kind, … } }`, one level deeper and with a collection the call never reads.
- Topics: rfc-0016, move, later-edits, sdk-ts, api, rfc-0009
