# 2026-11-29 · NOC-652 · A Tauri app runs the Rust core natively in its Rust process, with a thin bridge to the page, and no IndexedDB store is added

- Decided by: Carsten, 2026-11-29, on NOC-652 (Q1 A)
- Why: WebKitGTK 2.52, the WebView of Tauri on Linux, does not implement OPFS's sync access handle; no setting turns it on, and the upstream fix is in no release yet (spike, NOC-652). Running the core in the app's Rust process needs no WebView storage, uses native SQLite and the platform keystore, and covers Linux, macOS and Windows with one build. The page reaches the core through `nocentraldb::bridge`, which is already one call of CBOR bytes in and out. The docs also say which WebKitGTK release opens a database in the WebView itself (option a). RFC 0020 designs the integration (NOC-656).
- Instead of: a fallback store for the browser SDK on IndexedDB (option b), which is a second on-device format whose writes can be lost for tens of milliseconds after they resolve, against GENESIS principle 3; doing neither, and documenting only that a Tauri app on Linux waits for a WebKitGTK release with the fix.
- Topics: tauri, browser, storage, webkitgtk, sdk-ts, sdk-rust, rfc-0020
