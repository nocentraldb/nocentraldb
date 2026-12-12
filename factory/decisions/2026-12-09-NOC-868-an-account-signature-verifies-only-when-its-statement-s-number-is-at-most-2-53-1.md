# 2026-12-09 · NOC-868 · An account signature verifies only when its statement's number is at most 2^53 − 1

- Decided by: proposed by the coding agent (NOC-862, NOC-868); the owner decides with the review of the RFC's pull request
- Why: the verifier answers the statement's number, and TypeScript returns it as a `number`, which holds integers exactly only up to 2^53 − 1, as RFC 0005 says of `nc.int`. Refusing a larger number in both SDKs keeps their answers the same, which the vectors `valid-largest-number` and `number-too-large` pin. An account gets a new account key once for each lost device, so no real account comes near the limit; only the holder of the recovery key can write a statement at all.
- Instead of: a `bigint` in TypeScript, which every app would convert to compare; and a `number` that rounds above 2^53 − 1, so that two statements could answer the same number.
- Topics: rfc-0003, rfc-0009, public-api, accounts, format
