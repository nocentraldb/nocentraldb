---
type: security
tickets: [NOC-670, NOC-675]
components: [core]
---
## Description
RUSTSEC-2026-0620 reports wrong results in curve25519-dalek's AVX-512 backend, in all versions up to 5.0.0. The core's copy of curve25519-dalek 5, which HPKE key envelopes use through x25519-dalek, moves to the patched 5.1.0. The other copy, 4.1.3 through ed25519-dalek 2.2.0, has no patched release; it compiles the AVX-512 backend only on a nightly compiler, and the core builds on stable, so no build of ours contains the bug. A dated exception in `deny.toml` covers 4.1.3 until ed25519-dalek moves to 3.0.0 (NOC-675). Keys, signatures and every stored or wire byte stay the same.

## Advisory
RUSTSEC-2026-0620
