# 2026-12-13 · NOC-930, NOC-787 · The discard's option is `discardUnconfirmed`, Rust takes `Space::discard(Discard { discard_unconfirmed })`, and the notice says it is no proof the data is gone

- Decided by: Carsten, 2026-12-13, on NOC-930 (comment a3e9e255: "Ich stimme allen Empfehlungen zu"), accepting recommendation A of Q7
- Why: the owner accepted recommendation A: TypeScript: the option `discardUnconfirmed`, as on `nc.deleteDatabase`. Rust: `Space::discard(Discard { discard_unconfirmed })`, a plain struct with `Default` like `DeleteDatabase` (NOC-758). The notice text: "This device no longer holds its copy of this space. This is no proof that the data is gone: what was read, copied or exported before stays where it went."
- Instead of: Rust `Space::discard_unconfirmed()` beside `Space::discard()`.
- Topics: rfc-0009, public-names, sdk-ts, sdk-rust
