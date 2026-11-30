# 2026-11-29 · NOC-674 · A Tauri app keeps a reload's or a navigation's rich-text edit in the page outbox of NOC-655, and still holds a window's close and a quit for at most 1 s

- Decided by: Carsten, 2026-11-29, on NOC-674 (Q1 B)
- Why: in a Tauri app on WebKit, on macOS and Linux, nothing a page sends on `pagehide` reaches the plugin, as the test app measured (NOC-672). So a rich-text edit typed just before a reload or a navigation was lost there, while WebView2 on Windows kept it. The rich-text binding therefore uses the page outbox of NOC-655 in Tauri too. On a hide it puts what it has not written yet into `localStorage`, synchronously, and the next open writes it, as in a browser. This holds on every platform, so behaviour does not fork. The close and quit hold of NOC-669 (Q6) stays, so a closing window still writes through the plugin. The cost: an edit typed just before a reload waits in plaintext in the WebView's storage, where erasure does not reach it, until the next open writes it. RFC 0020 names that limit.
- Instead of: no outbox in Tauri, only the close and quit hold, which loses such an edit on macOS and Linux (A, the NOC-669 Q6 choice for a reload and a navigation).
- Topics: tauri, rfc-0020, rich-text, durability
- Supersedes: 2026-11-29-NOC-669-a-tauri-app-holds-a-window-s-close-and-a-quit-for-at-most-1-s-until-the-rich-text-writes-are-answered.md
