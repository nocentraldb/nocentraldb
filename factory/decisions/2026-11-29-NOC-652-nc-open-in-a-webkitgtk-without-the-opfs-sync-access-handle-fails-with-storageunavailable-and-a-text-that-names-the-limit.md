# 2026-11-29 · NOC-652 · nc.open in a WebKitGTK without the OPFS sync access handle fails with storageUnavailable and a text that names the limit

- Decided by: Carsten, 2026-11-29, on NOC-652 (Q2 A)
- Why: today the open fails with a misleading "acquire sync access handle: InvalidStateError", because WebKitGTK answers `NotSupportedError` once and then keeps the file locked. `storageUnavailable` is the code RFC 0009 already gives a browser without usable OPFS (NOC-347), and its text tells the developer that this WebKitGTK cannot keep a database and that a Tauri app runs the core natively instead. NOC-657 builds it, with the docs.
- Instead of: leaving the error as it is.
- Topics: browser, webkitgtk, errors, sdk-ts, tauri
