# 2026-11-29 · NOC-670 · curve25519-dalek 5 moves to 5.1.0, and 4.1.3 gets a dated RUSTSEC-2026-0620 exception until ed25519-dalek 3

- Decided by: Carsten (owner), on NOC-670, on pm's recommendation
- Why: RUSTSEC-2026-0620 (a scalar multiplication bug in curve25519-dalek's AVX-512 backend, x86_64 only) is patched only in 5.1.0 and later. The 5.x copy in Cargo.lock (hpke, x25519-dalek 3) moves to 5.1.0. The 4.1.3 copy (ed25519-dalek 2.2.0 and ncdb-core's direct pin) has no patched release; 4.1.3 compiles its AVX-512 backend only when its build script sees a nightly rustc (`cfg(nightly)`), and the workspace builds on stable 1.99.1, so the backend is in none of our builds. The exception in `deny.toml` names NOC-670 and expires on 2027-01-31. NOC-675 moves ed25519-dalek to 3.0.0 (curve25519-dalek 5), which removes 4.1.3 and the exception, and must merge before the expiry.
- Instead of: moving ed25519-dalek to 3.0.0 in this fix (NOC-675); an exception without the 5.1.0 bump; leaving `repo:advisories` red.
- Topics: dependencies, security-advisories, cargo
