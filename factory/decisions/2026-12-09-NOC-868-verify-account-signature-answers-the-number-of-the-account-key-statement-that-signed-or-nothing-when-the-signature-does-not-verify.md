# 2026-12-09 · NOC-868 · `verify_account_signature` answers the number of the account key statement that signed, or nothing when the signature does not verify

- Decided by: Carsten, 2026-12-09, NOC-868 (option 1)
- Why: the verifier keeps no state, so it accepts a signature by any account key a statement of the identity ever named, one replaced after a device was lost included. With the statement's number in the answer, an app's backend keeps the highest number it has seen for an identity and refuses lower ones, and the call stays stateless. TypeScript `nc.verifyAccountSignature` returns `Promise<number | null>`, Rust `nocentraldb::verify_account_signature` returns `Option<u64>`; RFC 0003's vectors pin the number for each case.
- Instead of: the lowest number the app accepts as an argument, which every caller must know before its first check; and a boolean, which leaves the app no way to act on an older account key.
- Topics: rfc-0003, rfc-0009, public-api, accounts, crypto
