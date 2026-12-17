# 2026-12-13 · NOC-934 · Rust gives `PairingChallenge::positions()`, `PairingChallenge::words()` and `fingerprint_word_list(position)` with fixed-size types

- Decided by: pm, 2026-12-13, NOC-934, under the owner's guidelines (2026-12-13-NOC-934-pairing-is-as-simple-for-the-user-as-possible-and-very-secure-like-a-device-code-flow.md)
- Why: `PairingChallenge::positions() -> [usize; 2]`, `PairingChallenge::words() -> [&'static str; 2]` and `fingerprint_word_list(position) -> Result<&'static [&'static str; 256], Error>`.
- Instead of: no other option was put to the owner on NOC-934.
- Topics: rfc-0019, pairing
