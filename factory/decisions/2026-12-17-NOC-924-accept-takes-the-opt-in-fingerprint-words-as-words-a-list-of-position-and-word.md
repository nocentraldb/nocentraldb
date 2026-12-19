# 2026-12-17 · NOC-924 · `accept` takes the opt-in fingerprint words as `words`, a list of `{ position, word }` counted from 1, in Rust `&[(usize, &str)]`

- Decided by: pm, 2026-12-17, on the design review of #737 (round 5); the owner confirmed the name in 2026-12-17-NOC-924-the-public-names-are-words-for-accept-s-opt-in-fingerprint-words-and-invalid-drop-for-the-relay-code.md
- Why: NOC-1000 has RFC 0023 and its API name the fingerprint-word check from the start, but gives it no name. `words` is a list of `{ position, word }`, as `db.account.fingerprintWordsMatch` takes it; in Rust a `&[(usize, &str)]`, as `Account::fingerprint_words_match` takes it. Positions count from 1, and a position outside 1 to 32 is `invalidValue`, as in NOC-994.
- Instead of: leaving the check's name to a later change, which NOC-1000 rules out.
- Topics: rfc-0023, public-api, sdk, invitations
