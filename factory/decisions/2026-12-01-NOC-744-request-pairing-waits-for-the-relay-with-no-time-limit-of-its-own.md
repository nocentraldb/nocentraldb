# 2026-12-01 · NOC-744 · While the relay cannot be reached, `requestPairing` waits for the connection and settles only on the relay's answer, with no time limit of its own

- Decided by: Carsten, 2026-12-01, on NOC-744, as pm recommended (NOC-732)
- Why: SDK calls have no offline error, and the app decides how long to show that it waits; `withdraw()` ends a posted request.
- Instead of: a time limit after which the call fails with `pairingExpired`.
- Topics: sdk, pairing, rfc-0009, rfc-0019
