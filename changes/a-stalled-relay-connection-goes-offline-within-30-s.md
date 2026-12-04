---
type: fix
tickets: [NOC-737, NOC-757]
introduced: 0.1.0
components: [sdk-rust, sdk-ts]
---
## Symptom

When the network to the relay stalled, dropping packets without closing the connection, `db.sync.current()` kept reporting `connected` while `unconfirmed` grew, often for many minutes. After an outage, a browser app could also wait up to two minutes before it tried the relay again, even after the network had come back.

## When

On a connection that stalls instead of closing, such as on a flaky Wi-Fi or mobile network, while the SDK sends changes. And in any app after an outage long enough for the backoff to grow.

## Cause

The SDK bounded the wait for each answer of the relay at 30 s, but not the send of the request. Once the socket's send buffer was full, a send waited until the operating system gave up on the connection. The backoff between attempts grew to two minutes everywhere, and nothing cut it short when the network returned.

## Fix

A request now counts as lost when its answer has not arrived 30 s after its send began, whether the send or the answer holds it up. The SDK then reports `offline` and reconnects; there is no new status. In a browser and in a Tauri app, the SDK waits at most 5 s between two attempts, and it reconnects after at most 1 s when the page's `online` event fires or a hidden page becomes visible again, with the backoff started over. Native agents and the MCP host keep waiting up to two minutes between attempts. The Rust SDK does not listen for the network returning natively yet. There is no new option or name.
