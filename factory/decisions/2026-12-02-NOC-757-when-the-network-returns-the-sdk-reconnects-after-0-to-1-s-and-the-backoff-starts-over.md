# 2026-12-02 · NOC-757 · When the network returns, the SDK reconnects after 0 to 1 s and the backoff starts over

- Decided by: Carsten, 2026-12-02 (NOC-757, comment 4906fd19; built in NOC-737)
- Why: after an outage the backoff may have grown to its longest wait, so the SDK would sit out a wait while the network is already back. When the network returns the SDK reconnects at once: in a browser on the page's `online` event and when a hidden page becomes visible, natively on a network change where the platform reports one. Each such reconnect waits a jitter of 0 to 1 s, so members that see the same network return do not reconnect in the same instant, and the backoff starts over. There is no app option and no new public name.
- Instead of: waiting out the backoff; an app call that tells the SDK the network is back.
- Topics: rfc-0007, rfc-0009, sync, browser, tauri, sdk-rust, sdk-ts
