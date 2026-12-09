# 2026-12-07 · NOC-862 · An account signature's context is 1 to 64 printable ASCII characters other than the space, and its bytes at most 65,536

- Decided by: proposed by the coding agent (NOC-862); the owner decides with the review of the RFC's pull request
- Why: a context names an app's use, such as "nexflow.it/agent-login"; printable ASCII has one encoding in every language, so no Unicode normalisation makes the same context two byte strings, and 64 bytes fit in the one-byte length. 64 KiB covers a challenge, a token or a hash; an app that signs more signs a hash of it, and a later raise of the limit breaks no signature. `db.account.sign` refuses either outside its limit with `invalidValue`, whose message names the limit and never the bytes; verification answers nothing (`null` in TypeScript, `None` in Rust), as for any signature that does not verify (NOC-868).
- Instead of: any UTF-8 text, which two apps could encode differently; and no limit on the bytes, which carries megabytes through the browser's worker for one signature.
- Topics: rfc-0003, rfc-0009, format, accounts, public-api
