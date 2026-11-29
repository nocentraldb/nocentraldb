# 2026-11-29 · NOC-669 · The Tauri plugin pins tauri exactly, and follows Tauri's releases

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q5 A)
- Why: every Rust dependency of the repository is pinned exactly, and check-pins holds the gate to it. An app then uses the Tauri release the plugin was built with. Tauri 3 is in alpha; the plugin moves to it once it is stable.
- Instead of: a range such as `tauri = "2"` (B), which lets an app choose its Tauri release but needs an exception to check-pins.
- Topics: tauri, rfc-0020, dependencies
