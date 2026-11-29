# 2026-11-29 · NOC-669 · nocentraldb exposes its bridge behind a hidden feature, which nocentraldb-wasm and tauri-plugin-nocentraldb turn on

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q9 A)
- Why: the bridge needs internals of `nocentraldb`, so it lives there as one `#[doc(hidden)] pub mod bridge` under the cargo feature `bridge`, off by default, with CBOR bytes in and out. Two crates turn the feature on: `nocentraldb-wasm`, never published on its own, for the browser's worker, and `tauri-plugin-nocentraldb`, a published crate, for a Tauri app's page. The message protocol stays internal and unversioned, so the crates and `@nocentraldb/sdk` release in lockstep, and the plugin refuses a page of another version (RFC 0020, "The packages"). No browser call of the Rust SDK becomes a public Rust name.
- Instead of: moving the bridge into a crate of its own (B), which would need the internals it uses made public.
- Topics: sdk-ts, sdk-rust, browser, wasm, api, tauri, rfc-0020
- Supersedes: 2026-11-12-NOC-176-nocentraldb-exposes-its-bridge-behind-a-hidden-feature.md
