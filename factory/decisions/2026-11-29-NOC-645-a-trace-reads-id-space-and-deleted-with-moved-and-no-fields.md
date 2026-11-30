# 2026-11-29 · NOC-645 · A trace reads `$id`, `$space` and `$deleted` with `$moved: { space }` and no fields, and every read's type gains an optional `$moved`

- Decided by: Carsten, 2026-11-29
- Why: a trace then carries what every read carries, and `Read<C>` gains only an optional `readonly $moved?: { readonly space: Id }`, so no app that reads `obj?.title` stops compiling; it still reads as RFC 0009's table puts it, since every field of a read is optional.
- Instead of: the literal `{ $id, $moved: { space } }`, which types `space.get` as `Read<C> | Trace | undefined` and makes every app narrow every get and subscribe.
- Topics: rfc-0016, move, sdk-ts, api, reads, rfc-0009
