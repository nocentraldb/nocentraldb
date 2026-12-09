# 2026-12-06 · NOC-815 · The causal version is `space.version(ids)` and `space.compare(a, b)`, with `Version` and `Order` in Rust

- Decided by: Carsten, 2026-12-06, NOC-815 Q1
- Why: plain words on the space handle, which holds the log the comparison walks. In TypeScript `space.version(ids)` returns a `Version`, a string, and `space.compare(a, b)` returns `"before"`, `"after"`, `"equal"` or `"concurrent"`. In Rust `Space::version(ids)` returns a `Version` that reads and writes the same text, and `Space::compare(&a, &b)` returns `Order { Before, After, Equal, Concurrent }`.
- Instead of: `causalVersion` and `compareVersions`, or `db.compare` instead of `space.compare`.
- Topics: rfc-0009, sdk-api
