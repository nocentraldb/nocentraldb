# 2026-11-29 · NOC-645 · The TypeScript `space.moves.conflicts()` gives `[{ id, space, lost }]` and comes with NOC-476

- Decided by: Carsten, 2026-11-29
- Why: RFC 0016 and RFC 0009 name `space.moves.conflicts()`; it mirrors the Rust SDK's `MoveConflict { id, moved_to, lost }`, with `space` for the space the winning move names, as in `laterEdits`, and `lost` the spaces the lost moves name. It is a few lines over the same bridge as the other `space.moves` calls.
- Instead of: a later ticket.
- Topics: rfc-0016, move, sdk-ts, api, rfc-0009
