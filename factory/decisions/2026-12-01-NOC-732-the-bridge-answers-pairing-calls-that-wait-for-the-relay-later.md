# 2026-12-01 · NOC-732 · The bridge answers each pairing call that waits for the relay with `{"later": n}` at once and sends its result as a `later` event; the call runs on the page's event loop in the browser and on a thread of its own natively

- Decided by: coding agent, NOC-732
- Why: The bridge answers one call at a time, so a call that waits for the relay, or for a person on another device, would hold back every call after it. `completed` can wait 10 minutes.
- Instead of: awaiting the relay inside the call, as `sync.isConfirmed` leaves the waiting to the TypeScript SDK.
- Topics: bridge, sdk-ts, pairing
