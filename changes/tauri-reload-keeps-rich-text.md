---
type: internal
tickets: [NOC-681]
components: [sdk-ts]
---
The Tauri test app checks on Linux, macOS and Windows that a rich-text edit typed 50 ms before a reload is kept through the page outbox, and RFC 0020 and the Tauri guide say the outbox covers a reload or a navigation in a Tauri app.
