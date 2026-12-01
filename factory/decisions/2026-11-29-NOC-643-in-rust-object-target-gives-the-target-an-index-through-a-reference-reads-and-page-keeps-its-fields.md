# 2026-11-29 · NOC-643 · In Rust, Object::target(reference) gives the target an index through a reference reads, and Page keeps its fields

- Decided by: Carsten, 2026-11-29, through pm (NOC-643)
- Why: The target belongs to the object it was read with, as `$targets` does in TypeScript, and a page's struct stays as it is, so no app that builds or matches a `Page` changes.
- Instead of: A field of targets on `Page`, which changes a public struct, or a method on `Page` that takes the item's index.
- Topics: rfc-0018, sdk-rust, public-api, queries, rfc-0009
