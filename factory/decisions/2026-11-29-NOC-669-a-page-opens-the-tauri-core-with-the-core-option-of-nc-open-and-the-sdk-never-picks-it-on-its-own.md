# 2026-11-29 · NOC-669 · A page opens the Tauri core with nc.open({ core: tauri() }), and the SDK never picks it on its own

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q2 A)
- Why: one explicit option keeps one import for a page shared between a browser and a Tauri app, and keeps where the data lives a choice the app states, as RFC 0009 asks of every open.
- Instead of: the same option under another name, `transport` or `runtime` (B); a separate entry point whose `nc.open` always runs in Tauri (C), which needs two imports and a build switch for a shared page; the SDK choosing Tauri when it finds the plugin (D), which makes where the data lives depend on a detection.
- Topics: tauri, rfc-0020, api, sdk-ts
