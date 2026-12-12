# 2026-12-09 · NOC-816 · The backed-up space keys are sealed with HPKE in base mode, suite X-Wing / HKDF-SHA256 / ChaCha20-Poly1305, and the backup seed is the X-Wing private key

- Decided by: Carsten, 2026-12-09, NOC-816 Q2 ("Q2 rec")
- Why: as recommended on NOC-816: HPKE (RFC 9180) in base mode with X-Wing (X25519 + ML-KEM-768, draft-connolly-cfrg-xwing-kem) as its KEM, HKDF-SHA256 and ChaCha20-Poly1305, from the `hpke` crate already in use with its `mlkem` feature, pure Rust. An X-Wing private key is a 32-byte seed, so the HKDF output of Q1 is the private key and the public key follows from it. A sealed key is 1,168 bytes (a 1,120-byte encapsulation, the 32-byte space key, a 16-byte tag); the backup public key is 1,216 bytes. Key envelopes stay on the v1 suite. The owner accepted that X-Wing is still a draft and that `ml-kem` and `x-wing` have no audit we know of; no suite field was asked for.
- Instead of: ML-KEM-768 alone, not hybrid, against NOC-771 option 1; `hpke-rs` with libcrux, a second HPKE implementation whose wasm32 path is less proven; a combiner of our own, hand-rolled crypto.
- Topics: rfc-0010, crypto, recovery, keys, format
