---
type: security
tickets: [NOC-670, NOC-675]
components: [core, relay]
---
## Description
RUSTSEC-2026-0620 reports wrong results from scalar multiplication in curve25519-dalek's AVX-512 backend, in every release up to 5.0.0, on x86_64 only. The core now uses ed25519-dalek 3.0.0 and the patched curve25519-dalek 5.1.0, and it no longer carries 4.1.3 or 5.0.0. Our default builds and the WebAssembly build never compiled that backend. A crate that embeds the core and builds for an x86_64 CPU with AVX-512 IFMA, for example with `-C target-cpu=native`, compiled it into 5.0.0, which the core used for X25519. Keys, signatures and every stored or wire byte stay the same.

## Advisory
RUSTSEC-2026-0620
