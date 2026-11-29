# 2026-11-29 · NOC-669 · A Tauri app gets the crate tauri-plugin-nocentraldb and the subpath @nocentraldb/sdk/tauri, which exports tauri()

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q1 A)
- Why: `tauri-plugin-<name>` is Tauri's naming convention for plugin crates, which its tooling and its users look for. The TypeScript side is a subpath of the SDK because `tauri()` plugs into the SDK's internal `Core` and `connect`, so no internal name becomes public, and a browser bundle that never imports the subpath ships none of it (RFC 0020, "The packages").
- Instead of: a separate npm package `@nocentraldb/tauri` (B), which would make `Core` and `connect` public and add a third version to keep in step; a crate named `nocentraldb-tauri` (C), against Tauri's convention.
- Topics: tauri, rfc-0020, api, sdk-ts, sdk-rust
