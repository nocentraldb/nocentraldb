---
type: breaking
tickets: [NOC-659, NOC-654, NOC-637]
components: [sdk-rust, sdk-ts]
---
## Problem
A member added to a space with a long history saw nothing of it in `db.spaces.list()` until its copy held the space's key, which could take minutes. The app could not tell a space it was joining from one it did not have.

## Use
`db.spaces.list()` and `db.spaces.subscribe()` list a space from the moment the relay names it, with `joining: true` and `model: null` until it opens; `db.spaces.get` answers `notFound` for it until then. The subscriber is called when the space starts joining and again when it opens.

```ts
for (const space of await db.spaces.list()) {
  if (space.joining) console.log(`joining ${space.id}`);
  else console.log(`${space.id}: ${space.model}`);
}
```

In Rust, `SpaceInfo` has `joining: bool` and `model: Option<SpaceModel>`.

## Migration
TypeScript: a space entry's `model` is now `"ours" | "another" | null`, and the entry has `joining`. Code that passes every listed id to `db.spaces.get` skips entries with `joining: true`, or waits until they open.

Rust: `SpaceInfo::model` is `Option<SpaceModel>`, `None` while `joining` is true; compare with `Some(SpaceModel::Ours)`. `SpaceInfo` is `#[non_exhaustive]`, so code outside the SDK can no longer build one with a struct literal or match it without `..`; read its fields instead.
