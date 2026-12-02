# 2026-12-02 · NOC-757 · Reconnects wait at most 5 s in a browser and a Tauri app, and up to a few minutes for native agents and the MCP host

- Decided by: Carsten, 2026-12-02 (NOC-757, comment 4906fd19; built in NOC-737)
- Why: a person in front of a browser or a Tauri app waits for the relay after an outage, while an agent or the MCP host has nobody waiting and 1,000 of them must not reconnect in the same second. The longest wait between two attempts is therefore 5 s for a database a page opened, in a browser or a Tauri app, and stays up to a few minutes (2 minutes in the SDK) for a native agent and the MCP host. There is no app option and no new public name.
- Instead of: one cap of a few minutes everywhere, which RFC 0007 said before; an option an app sets.
- Topics: rfc-0007, rfc-0009, sync, browser, tauri, sdk-rust, sdk-ts
