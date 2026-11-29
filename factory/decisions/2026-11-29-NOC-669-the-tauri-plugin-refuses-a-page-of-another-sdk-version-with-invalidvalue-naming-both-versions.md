# 2026-11-29 · NOC-669 · The Tauri plugin refuses a page of another SDK version with invalidValue, and the text names both versions

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q4 A)
- Why: the crate reaches the app through Cargo and the subpath through npm, so the two can differ, while the bridge protocol is not versioned. The page's `open` sends the SDK's version, and the plugin refuses one that differs from its own, with a text that names both and says to update both together. The two packages are released together anyway.
- Instead of: the same refusal under a new error code such as `versionMismatch` (B); a versioned protocol that accepts a difference (C), which would need a rule for old pages at every later change of a call.
- Topics: tauri, rfc-0020, errors, versions
