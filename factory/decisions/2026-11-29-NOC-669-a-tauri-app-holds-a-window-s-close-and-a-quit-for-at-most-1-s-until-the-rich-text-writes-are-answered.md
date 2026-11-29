# 2026-11-29 · NOC-669 · A Tauri app holds a window's close and a quit for at most 1 s until the rich-text writes are answered, and uses no localStorage outbox

- Decided by: Carsten, 2026-11-29, on NOC-669 (Q6 A)
- Why: in Tauri the core outlives the page, so the only gap is a write that has not yet left a page that goes away. Where the plugin sees that coming, at a window's close and a quit, it waits for the bindings' writes, for at most one second, so no plaintext has to wait in the WebView's storage, where erasure does not reach it. Whether a reload's `pagehide` write leaves the page is measured on all three platforms.
- Instead of: the NOC-655 page outbox in Tauri too (B), which keeps content in plaintext in localStorage; no hold on close, only naming the limit (C).
- Topics: tauri, rfc-0020, rich-text, durability
