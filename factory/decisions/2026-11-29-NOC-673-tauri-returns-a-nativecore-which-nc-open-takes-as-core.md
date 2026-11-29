# 2026-11-29 · NOC-673 · tauri() returns a NativeCore, the opaque type nc.open takes as core

- Decided by: Carsten, 2026-11-29, on NOC-673 (Q3 A)
- Why: the type names what it is, a core that runs outside the page, natively. A later native host could give one too, without a new option type. It is opaque: the app passes it on as `tauri()` gives it, and what it starts stays internal to the SDK, so `Core` and `connect` never become public names (NOC-669, Q1).
- Instead of: `TauriCore` (B).
- Topics: tauri, rfc-0020, api, sdk-ts
