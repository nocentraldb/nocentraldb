# 2026-12-01 · NOC-744 · A second `requestPairing` while this database's first request is open is refused on the device with `notAllowed`, before anything reaches the relay

- Decided by: Carsten, 2026-12-01, on NOC-744, as pm recommended (NOC-732)
- Why: The relay holds one open request per member and would answer `rate_limited`, a code the SDK has no error for; the app withdraws the first request to ask again.
- Instead of: passing the relay's `rate_limited` through as another error code.
- Topics: sdk, pairing, rfc-0009, rfc-0019
