# 2026-12-28 · NOC-1049 · Every `pairingExpired` carries a `reason`: `lapsed`, `withdrawn`, `answered`, `notWaiting` or `replaced`

- Decided by: pm (pm, 2026-12-28, NOC-1049), following the owner's Option A on NOC-1049 (Carsten, 2026-12-28), on a card that named the reason "replaced"
- Why: the owner chose that a member's new pairing request replaces its open request, which the relay closes with the reason `"replaced"` (2026-12-28-NOC-1049-a-member-s-new-pairing-request-replaces-its-open-request-which-closes-as-replaced.md). So the reasons of NOC-1035 gain a fifth, `"replaced"`, and the rest stands as NOC-1035 decided it. A device of the account reports the reason of the request's `pairing-closed`, with `"replaced"` as `"replaced"`, and its own text says to answer the newer request. In Rust, `Error::reason()` gives exactly these five strings; in TypeScript, `NcError.reason` is their union.
- Instead of: reporting `"replaced"` as `"lapsed"`, which would tell the person to start pairing again on the new device, when the newer request is already waiting on the account's device.
- Topics: rfc-0019, rfc-0009, pairing, errors, sdk-ts, sdk-rust
- Supersedes: 2026-12-23-NOC-1035-every-pairingexpired-carries-a-reason-lapsed-withdrawn-answered-or-notwaiting.md
