# 2026-12-19 · NOC-935 · `challenged` fails with `pairingExpired` when the request was answered before the new device learned the positions

- Decided by: pm, 2026-12-19, on NOC-935
- Why: RFC 0019 says `challenged` resolves once a device of the account challenged the request and rejects as `completed` does when the request closes unchallenged, but not what it does when the new device learns only that the request was answered, as when it missed the live `pairing-challenge` and `pairing-status` returns the answer, which carries no positions. Then `challenged` in TypeScript, `PairingRequest::challenged()` in Rust, fails with `pairingExpired`, since there are no positions to show; `completed` still completes the pairing.
- Instead of: waiting on, which never resolves; or resolving without positions or words, which breaks the type the RFC gives.
- Topics: pairing, sdk, rfc-0019
