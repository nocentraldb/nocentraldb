# 2026-11-29 · NOC-674 · The gate skips the Tauri plugin on Linux without the WebKitGTK headers, and the plugin's own CI job runs it on three platforms

- Decided by: Carsten, 2026-11-29, on NOC-674 (Q2 B)
- Why: Tauri links GTK and WebKitGTK on Linux, so building tauri-plugin-nocentraldb needs `libwebkit2gtk-4.1-dev`. Requiring it of the gate would add a system package to CI's `gates` job and to every agent's container. Instead, the plugin's `lint` and `test` skip on a Linux machine without those headers and say why, and always run on macOS and Windows (`scripts/tauri-plugin-gate.mjs`). `.github/workflows/tauri.yml` runs the plugin, the bridge's native sessions and the test app on ubuntu-24.04, macos-latest and windows-latest for every pull request that touches the plugin, the bridge or the SDK. The `gates` job installs nothing for it.
- Instead of: the `gates` job and the agents' environment installing WebKitGTK, so the gate builds and tests the plugin everywhere (A).
- Topics: tauri, rfc-0020, gates, ci
