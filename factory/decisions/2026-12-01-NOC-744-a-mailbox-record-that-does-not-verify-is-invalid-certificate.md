# 2026-12-01 · NOC-744 · A mailbox record that does not verify under the identity the app gave fails `requestPairing` with `invalidCertificate`, and nothing is sealed

- Decided by: Carsten, 2026-12-01, on NOC-744, as pm recommended (NOC-732)
- Why: It is a signature that does not hold, as a pairing answer that does not hold is `invalidCertificate`.
- Instead of: `unknownMailbox`, which says the relay holds no mailbox, or `invalidValue`.
- Topics: sdk, pairing, rfc-0009, rfc-0019
