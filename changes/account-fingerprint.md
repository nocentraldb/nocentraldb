---
type: feature
tickets: [NOC-994]
components: [core, sdk-rust, sdk-ts]
---
## Problem
After a pairing, a person could not confirm on a device they trust that it and the new device hold the same account: the SDKs gave the account's identity as 64 hex digits, but not its fingerprint as words, and no way to check a few words against it.

## Use
Every device of the account gives the same fingerprint, the one `members.list()` gives as `account` for the database's own member. Show it on the new device, and check the words the person types from it on the trusted one:

```ts
const words = await db.account.fingerprintWords(); // on the new device: 32 words, or null while waiting to be paired

// on the trusted device, with the words the person typed at positions the app picked
const same = await db.account.fingerprintWordsMatch([
  { position: 3, word: typed[0] },
  { position: 17, word: typed[1] },
  { position: 28, word: typed[2] },
]);
```

`db.account.fingerprint()` gives the same fingerprint as twelve blocks of five digits. In Rust, `db.account().fingerprint()` returns `Option<Fingerprint>`, and `db.account().fingerprint_words_match(&[(3, "…"), (17, "…")])` returns `Result<bool, Error>`. Positions count from 1; letter case does not matter. No words, or a position outside 1 to 32, fail with `invalidValue`.
