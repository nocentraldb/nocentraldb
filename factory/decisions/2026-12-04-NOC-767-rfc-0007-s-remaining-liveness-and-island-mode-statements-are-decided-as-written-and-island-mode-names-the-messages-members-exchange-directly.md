# 2026-12-04 · NOC-767 · RFC 0007's remaining Liveness and Island mode statements are decided as written, and Island mode names the messages members exchange directly

- Decided by: Carsten, 2026-12-04 (NOC-767, comment 9f95301e, "Option 1", as pm recommended)
- Why: the design review of #625 (NOC-737) found statements of RFC 0007's "Liveness" and "Island mode" that describe the design or shipped behaviour but that no decision stated. They are decided as RFC 0007 states them:
  1. A relay may close any connection at any time; API Gateway closes every connection after 2 hours.
  2. On reconnect, the member pushes every change in its log that has no relay position yet, in the order of its local log, in pushes of at most 32.
  3. Members reject a revoked author's changes above the cutoff too, so the verdict is the same everywhere; the change stays in the logs of the members that hold it, and the SDK reports it.
  4. Changes made on an island reach the members on other islands only when a path exists again, through the relay or directly between members.
  5. In a browser or a Tauri app, the network returns when the page's `online` event fires and when a hidden page becomes visible again.
  6. A relay that comes back after losing data, restored from a backup or empty, draws a new relay epoch.
  7. Membership changes and key rotations made on an island are control changes like any other.
  8. The member sends `ping {req}` and the relay answers `pong {req}`.
  9. After the relay closes a connection, the member reconnects, authenticates again and resubscribes from its cursors.
  10. On reconnect, the member authenticates and, for every space, pulls from its last confirmed cursor up to the head.
  11. The changes the member pushes on reconnect are its own changes and the ones it received directly from other members.
  12. After pushing, the member subscribes from its new cursor.
  13. Members that reach each other directly exchange changes with the same messages as with the relay: `push`, and `pull` or `subscribe` with the other member's own local positions as the cursor. A member that answers runs the same checks as the relay, plus decryption.
- Instead of: deciding the points one by one in tickets of their own; for point 5, only the browser, which NOC-757 named; for point 13, leaving the messages to the later RFC on how members find each other, which RFC 0007's "What this RFC does not cover" and "Agreement with GENESIS.md and RFC 0001" already contradicted.
- Topics: rfc-0007, liveness, sync, relay, island-mode
