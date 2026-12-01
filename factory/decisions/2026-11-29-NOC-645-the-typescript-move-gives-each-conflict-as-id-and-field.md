# 2026-11-29 · NOC-645 · The TypeScript `space.move` gives each field that held a conflict as `{ id, field }`

- Decided by: Carsten, 2026-11-29
- Why: it names the object and the field the move resolved, in the object form the TypeScript SDK already gives a pair in, as `createAdHoc`'s `copies: [{ source, copy }]`; the Rust SDK's `conflicts` is the same pair, `(ObjectId, String)`.
- Instead of: a tuple `[id, field]`, as Rust has it, which reads by position.
- Topics: rfc-0016, move, sdk-ts, api, rfc-0009
