# 2026-12-01 · NOC-732 · The TypeScript SDK picks the two positions of an incoming request's `challenge()` itself, from `crypto.getRandomValues`, and passes them beside the typed words to the core

- Decided by: coding agent, NOC-732
- Why: RFC 0019 picks new positions at each `current()`, which the TypeScript SDK answers from the last `pairingRequests` event without asking the core; the core checks the words at the positions it is given, as for the recovery code.
- Instead of: positions the core picks once per event, which every `current()` would then repeat.
- Topics: sdk-ts, pairing
