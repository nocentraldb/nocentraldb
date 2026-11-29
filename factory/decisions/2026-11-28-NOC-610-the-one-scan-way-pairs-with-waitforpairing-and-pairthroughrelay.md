# 2026-11-28 · NOC-610 · The one-scan way pairs with waitForPairing on the new device and pairThroughRelay on the account's device

- Decided by: Carsten, 2026-11-28, on NOC-610 (option A)
- Why: the new device calls `db.account.waitForPairing({ identity })`, which returns `PairingWait { until, completed, withdraw() }`; the account's device, after the person scanned the invitation, calls `db.account.pairThroughRelay({ kind, invitation })`, which returns `{ added, askAdmins }`. In Rust they are `wait_for_pairing(&identity)` and `pair_through_relay(PairKind, &invitation)`. Each name says what it does on the device that calls it, beside `requestPairing` and `pair`. It completes the names NOC-601 left open for RFC 0019's one-scan way.
- Instead of: `awaitAnswer` and `sendPairing`, where "send" hides that the call also adds the new device to the account's spaces, as `pair` does (B); or options on `requestPairing` and `pair`, the per-mode style NOC-601 did not take (C).
- Topics: pairing, sdk, sdk-ts, sdk-rust, rfc-0019, rfc-0009
