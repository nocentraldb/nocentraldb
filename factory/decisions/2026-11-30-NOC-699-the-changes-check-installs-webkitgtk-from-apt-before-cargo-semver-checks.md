# 2026-11-30 · NOC-699 · The changes check installs WebKitGTK from apt before cargo-semver-checks

- Decided by: Carsten, 2026-11-30, on NOC-699 (option A for `changes`).
- Why: cargo-semver-checks builds the rustdoc of every publishable crate the base also has. Without WebKitGTK's headers, `tauri-plugin-nocentraldb` fails to build there, and the job reads that failure as a breaking change. `changes` is a pull-request check, not a browser or release workflow, so NOC-221's rule against apt does not cover it. The step installs `libwebkit2gtk-4.1-dev` with apt retries and a 10-minute bound, only when there are crates to check. An apt outage then fails the job at that step, and a re-run is the remedy.
- Instead of: running the whole `changes` job in the WebKitGTK image, which would have to hold proto, Node and Rust as well; or leaving the plugin's public API unchecked for breaking changes.
- Topics: ci, tauri, release
