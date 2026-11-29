# 2026-11-29 · NOC-682 · A database waiting to be paired reads `origin` as `null` until its pairing completes

- Decided by: Carsten, 2026-11-29, on NOC-682 (Q3, A)
- Why: it holds no account yet, as `db.account.identity` says with `null`, so it keeps no note. TypeScript's type is `"created" | "paired" | "recovered" | null`, Rust's `Option<AccountOrigin>`; completing the pairing gives `paired`. A sub-agent, which holds no account, reads `null` too.
- Instead of: a call that fails with `notAllowed` (B), which would need a method instead of a read-only field; `paired` ahead of time (C), which claims a pairing that has not happened.
- Topics: rfc-0010, rfc-0009, accounts, pairing, public-names, sdk-ts, sdk-rust
