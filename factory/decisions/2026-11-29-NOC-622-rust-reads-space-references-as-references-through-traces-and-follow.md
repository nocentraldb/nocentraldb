# 2026-11-29 · NOC-622 · Rust names space.references as space.references().through_traces() -> Vec<StaleReference> and follow(&stale) -> Written

- Decided by: Carsten (2026-11-29, NOC-622, Q1 A, Q2 A, Q3, Q4 A)
- Why: The names follow TypeScript's throughTraces and follow in the Rust SDK's snake case and its existing style, with StaleReference { collection, id, field, now: Reference } marked #[non_exhaustive] so it can grow.
- Instead of: Rust names of their own, which the RFC did not give.
- Topics: rfc-0018, rfc-0009, references, sdk-api, rust
