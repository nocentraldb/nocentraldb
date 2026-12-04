# 2026-12-02 · NOC-737 · A request's 30 s run from the start of its send, and the network returning cuts only a wait between attempts

- Decided by: the coding agent, on NOC-737 (choices below the SDK; pm informed)
- Why: on a stalled TCP connection a send blocks once the socket's send buffer is full, and only the operating system ends it, after many minutes. The session therefore sets a request's answer due 30 s after its send began, and the send and the wait for the answer both count against that one bound. The network returning ends a wait between two attempts; a connection that is up stays, since a connection that is really lost fails its next request within 30 s anyway. The 5 s cap goes with how a database was opened: through the bridge, which only a page uses (the browser's worker and the Tauri plugin), and every database the SDK opens on wasm32.
- Instead of: a bound on the answer alone, which let a blocked send hold the session; a second 30 s for the send; dropping a connection that is up whenever a page turns visible, which would reconnect every time a person switched tabs.
- Topics: sync, liveness, sdk-rust, rfc-0007
