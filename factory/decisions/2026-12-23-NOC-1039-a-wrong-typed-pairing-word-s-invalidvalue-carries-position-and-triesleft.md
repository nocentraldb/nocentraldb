# 2026-12-23 · NOC-1039 · A wrong typed pairing word's `invalidValue` carries `position` and `triesLeft`

- Decided by: the owner (Carsten, 2026-12-23, NOC-1039: "Mach das so", on pm's proposal)
- Why: `IncomingPairing.accept` rejects a pair of typed words that does not match with `invalidValue`, and only its message named the first or the second word; an app had to parse text and count the attempts itself (nexus-flow, 2026-12-23). The error now carries two optional fields, set only on that rejection, as `fingerprint` is set only on `unknownAccount`: `position`, `1 | 2`, the first word that does not match, and `triesLeft`, the pairs of words still allowed before the request is declined, 2 and then 1. The third pair that does not match still fails with `pairingDeclined`, without either field. In Rust, `Error::position()` and `Error::tries_left()`, each an `Option<u8>`; the bridge answers them as `"position"` and `"triesLeft"`.
- Instead of: one field per word that does not match, which names more than the person needs to fix it; a count of the attempts made, which leaves the app to know the limit of three.
- Topics: rfc-0019, rfc-0009, pairing, errors, sdk-ts, sdk-rust
